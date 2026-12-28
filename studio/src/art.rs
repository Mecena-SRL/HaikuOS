//! Disegno vettoriale di Haiku Studio: superficie a 32 bit, testo, finestre, tile, personaggi,
//! mostri, sfondi a strati e piano in prospettiva (Mode 7). Tutto con `haiku_engine::raster`
//! (antialiasing) e il font di sistema `haiku_gui::vfont`. Nessuna immagine bitmap.
//!
//! Spazi di disegno: una tile è un quadrato di 16 unità; un personaggio è alto 32 unità con i
//! piedi in (0, 0) e la y verso l'alto negativa. `G` trasforma le unità in pixel (con specchio,
//! ritaglio e nebbia) e riusa un solo `Path` per tutte le forme di una chiamata.

use crate::model::{Dir, Map, Project};
use alloc::vec;
use alloc::vec::Vec;
use core::f32::consts::{PI, TAU};
use haiku_engine::raster::{cos, mix, sin, sqrt, Path, Surface};
use haiku_gui::layout::Rect;
use haiku_gui::palette::Tok;
use haiku_gui::render::Canvas;

mod auto;
pub use auto::{map_layer, map_over, piece_ghost};

// ---------------------------------------------------------------- tavolozza

/// Inchiostro: contorni, occhi, testo scuro.
pub const INK: u32 = 0x1A1C2C;
/// Carta: testo chiaro.
pub const PAPER: u32 = 0xF4F4F8;
/// Finestra di gioco: blu in alto e in basso.
pub const PANEL: u32 = 0x2C428F;
pub const PANEL_DARK: u32 = 0x0E1636;
/// Bordo chiaro delle finestre.
pub const BORDER: u32 = 0xDCE6FF;
/// Testo secondario.
pub const MUTED: u32 = 0x9AA6C8;
/// Oro: cursore, monete, evidenziazioni.
pub const GOLD: u32 = 0xF2C94C;
/// Barre: punti vita, punti magia, tempo attivo.
pub const HP: u32 = 0x5BD46A;
pub const MP: u32 = 0x4FA3F7;
pub const ATB: u32 = 0xF2C94C;
pub const DANGER: u32 = 0xE5484D;

const WHITE: u32 = 0xFFFFFF;
const GRASS: u32 = 0x5DAE4B;
const WATER: u32 = 0x3C7DD9;
const FLOOR: u32 = 0xA0703C;
const STONE: u32 = 0x5A5560;
const FACADE: u32 = 0xD9C4A0;
const TRUNK: u32 = 0x6B4423;
const CAPE: u32 = 0xC0392B;
const STEEL: u32 = 0xA7B0BC;
const BOOKS: [u32; 7] = [0xC0392B, 0x2E86C1, 0x27AE60, 0xF1C40F, 0x8E44AD, 0xE67E22, 0x16A085];
const PETALS: [u32; 5] = [0xFFFFFF, 0xFFD54A, 0xFF7AA8, 0xB08CFF, 0xFF8A5C];

/// Più scuro (verso un indaco profondo, non il nero: ombre morbide).
pub const fn dk(c: u32, t: u32) -> u32 {
    mix(c, 0x14102A, t)
}

/// Più chiaro (verso un bianco caldo).
pub const fn lt(c: u32, t: u32) -> u32 {
    mix(c, 0xFFFBEA, t)
}

/// Radice quadrata veloce (stima dai bit e un passo di Newton, errore < 0,2%): basta per i
/// bordi delle forme, che hanno comunque l'antialiasing.
fn fsqrt(x: f32) -> f32 {
    if x <= 0.0 {
        return 0.0;
    }
    let r = f32::from_bits((x.to_bits() >> 1) + 0x1FBD_1DF5);
    0.5 * (r + x / r)
}

/// Hash intero di due coordinate e un seme.
fn hash(a: i32, b: i32, k: u32) -> u32 {
    let mut h = (a as u32).wrapping_mul(0x9E37_79B1) ^ (b as u32).wrapping_mul(0x85EB_CA77) ^ k.wrapping_mul(0xC2B2_AE3D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^ (h >> 12)
}

/// Numero in [0, 1) dal seme `h` e dall'indice `i`.
fn rnd(h: u32, i: u32) -> f32 {
    (hash(h as i32, i as i32, 7) & 0xFFFF) as f32 / 65536.0
}

/// Punto pseudo-casuale in [lo, hi]² (per i dettagli delle tile).
fn pt(h: u32, i: u32, lo: f32, hi: f32) -> (f32, f32) {
    (lo + rnd(h, 2 * i) * (hi - lo), lo + rnd(h, 2 * i + 1) * (hi - lo))
}

// ---------------------------------------------------------------- superficie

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
        let rgb = crate::theme::tinta(rgb);
        let p = &mut self.px[(y * self.w + x) as usize];
        *p = if a == 255 { rgb } else { mix(*p, rgb, a as u32) };
    }
    fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, rgb: u32) {
        let (x0, y0) = (x.max(0), y.max(0));
        let (x1, y1) = ((x + w).min(self.w), (y + h).min(self.h));
        if x1 <= x0 {
            return;
        }
        let rgb = crate::theme::tinta(rgb);
        for yy in y0..y1 {
            let row = (yy * self.w) as usize;
            self.px[row + x0 as usize..row + x1 as usize].fill(rgb);
        }
    }
}

/// Superficie ritagliata al rettangolo [x0, x1) × [y0, y1).
struct Clip<'a, S: Surface + ?Sized> {
    s: &'a mut S,
    r: [i32; 4],
}

impl<S: Surface + ?Sized> Surface for Clip<'_, S> {
    fn width(&self) -> i32 {
        self.r[2]
    }
    fn height(&self) -> i32 {
        self.r[3]
    }
    fn blend(&mut self, x: i32, y: i32, rgb: u32, a: u8) {
        if x >= self.r[0] && y >= self.r[1] && x < self.r[2] && y < self.r[3] {
            self.s.blend(x, y, rgb, a);
        }
    }
    fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, rgb: u32) {
        let (x0, y0) = (x.max(self.r[0]), y.max(self.r[1]));
        let (x1, y1) = ((x + w).min(self.r[2]), (y + h).min(self.r[3]));
        if x1 > x0 && y1 > y0 {
            self.s.fill_rect(x0, y0, x1 - x0, y1 - y0, rgb);
        }
    }
    fn snap(&self) -> bool {
        self.s.snap()
    }
}

/// Penna: tracciato riusato, trasformazione (origine, scala per asse, specchio), ritaglio, nebbia.
/// Si aggiungono forme (`e`, `r`, `pg`, `sg`, `mv`...) e poi `go` le riempie tutte insieme.
struct G<'a, S: Surface + ?Sized> {
    s: &'a mut S,
    p: Path,
    ox: f32,
    oy: f32,
    ax: f32,
    ay: f32,
    clip: [i32; 4],
    fog: u32,
    fog_t: u32,
    /// Opacità di tutto ciò che si disegna (255 = piena): livello sopra semitrasparente nell'editor.
    alpha: u32,
    /// Rettangoli arrotondati ed ellissi riempiti a parte per righe: costano solo la loro area.
    rects: [Span; 64],
    nr: usize,
}

impl<'a, S: Surface + ?Sized> G<'a, S> {
    fn new(s: &'a mut S) -> Self {
        let clip = [0, 0, s.width(), s.height()];
        G { s, p: Path::new(), ox: 0.0, oy: 0.0, ax: 1.0, ay: 1.0, clip, fog: 0, fog_t: 0, alpha: 255, rects: [Span::Rect(0.0, 0.0, 0.0, 0.0, 0.0); 64], nr: 0 }
    }
    /// Origine in pixel e pixel per unità.
    fn at(&mut self, ox: f32, oy: f32, k: f32) {
        (self.ox, self.oy, self.ax, self.ay) = (ox, oy, k, k);
    }
    fn set_clip(&mut self, x0: i32, y0: i32, x1: i32, y1: i32) {
        self.clip = [x0.max(0), y0.max(0), x1.min(self.s.width()), y1.min(self.s.height())];
    }
    /// Cella di tile: 16 unità sul lato `size`, ritagliata.
    fn cell(&mut self, x: i32, y: i32, size: i32) {
        self.at(x as f32, y as f32, size as f32 / 16.0);
        self.set_clip(x, y, x + size, y + size);
    }
    fn tx(&self, x: f32) -> f32 {
        self.ox + x * self.ax
    }
    fn ty(&self, y: f32) -> f32 {
        self.oy + y * self.ay
    }
    fn k(&self) -> f32 {
        self.ax.abs().min(self.ay.abs())
    }
    /// Rettangolo in pixel per il riempimento veloce (se c'è posto).
    fn quick(&mut self, sp: Span) -> bool {
        if self.nr == self.rects.len() {
            return false;
        }
        self.rects[self.nr] = sp;
        self.nr += 1;
        true
    }
    fn e(&mut self, cx: f32, cy: f32, rx: f32, ry: f32) {
        let (x, y) = (self.tx(cx), self.ty(cy));
        let (rx, ry) = (rx * self.ax.abs(), ry * self.ay.abs());
        // Punto più piccolo di un pixel: un quadrato della stessa area basta.
        let sp = if rx < 0.8 && ry < 0.8 { Span::Rect(x - rx * 0.886, y - ry * 0.886, x + rx * 0.886, y + ry * 0.886, 0.0) } else { Span::Ell(x, y, rx, ry) };
        if self.quick(sp) {
            return;
        }
        self.p.ellipse(x, y, rx, ry, false);
    }
    fn r(&mut self, x: f32, y: f32, w: f32, h: f32, rad: f32) {
        let (x0, x1, y0, y1) = (self.tx(x), self.tx(x + w), self.ty(y), self.ty(y + h));
        let (x0, x1, y0, y1) = (x0.min(x1), x0.max(x1), y0.min(y1), y0.max(y1));
        let rad = rad * self.k();
        if self.quick(Span::Rect(x0, y0, x1, y1, rad)) {
            return;
        }
        self.p.round_rect(x0, y0, x1 - x0, y1 - y0, rad, false);
    }
    /// Filo d'erba: triangolo da (x0, y0) largo `w` alla punta (x1, y1).
    fn bl(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, w: f32) {
        let q = [(x0 - w / 2.0, y0), (x0 + w / 2.0, y0), (x1, y1), (x1, y1)];
        if !self.quad(q) {
            self.pg(&q[..3]);
        }
    }
    /// Quadrilatero convesso (unità) come riga di span, se c'è posto.
    fn quad(&mut self, q: [(f32, f32); 4]) -> bool {
        let q = q.map(|(x, y)| (self.tx(x), self.ty(y)));
        self.quick(Span::Quad(q))
    }
    /// Nastro spesso `w` lungo la spezzata (estremi tagliati): pochi lati, per onde e crepe.
    fn rb(&mut self, pts: &[(f32, f32)], w: f32) {
        let n = pts.len().min(24);
        if n < 2 {
            return;
        }
        let mut b = [(0f32, 0f32); 48];
        for i in 0..n {
            let (a, c) = (pts[i.saturating_sub(1)], pts[(i + 1).min(n - 1)]);
            let (dx, dy) = (c.0 - a.0, c.1 - a.1);
            let l = sqrt(dx * dx + dy * dy).max(1e-4);
            let (nx, ny) = (-dy / l * w / 2.0, dx / l * w / 2.0);
            b[i] = (pts[i].0 + nx, pts[i].1 + ny);
            b[2 * n - 1 - i] = (pts[i].0 - nx, pts[i].1 - ny);
        }
        // Un quadrilatero per tratto se c'è posto, altrimenti un poligono.
        if self.nr + n - 1 <= self.rects.len() {
            for i in 0..n - 1 {
                self.quad([b[i], b[i + 1], b[2 * n - 2 - i], b[2 * n - 1 - i]]);
            }
        } else {
            self.pg(&b[..2 * n]);
        }
    }
    fn pg(&mut self, pts: &[(f32, f32)]) {
        let mut b = [(0f32, 0f32); 48];
        let n = pts.len().min(48);
        for i in 0..n {
            b[i] = (self.tx(pts[i].0), self.ty(pts[i].1));
        }
        self.p.polygon(&b[..n], false);
    }
    fn sg(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, w: f32) {
        let (a, b, c, d) = (self.tx(x0), self.ty(y0), self.tx(x1), self.ty(y1));
        self.p.segment(a, b, c, d, w * self.k());
    }
    fn pl(&mut self, pts: &[(f32, f32)], w: f32) {
        for i in 1..pts.len() {
            self.sg(pts[i - 1].0, pts[i - 1].1, pts[i].0, pts[i].1, w);
        }
    }
    fn mv(&mut self, x: f32, y: f32) {
        self.p.move_to(self.tx(x), self.ty(y));
    }
    fn ln(&mut self, x: f32, y: f32) {
        self.p.line_to(self.tx(x), self.ty(y));
    }
    fn qu(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.p.quad_to(self.tx(cx), self.ty(cy), self.tx(x), self.ty(y));
    }
    fn cu(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        self.p.cubic_to(self.tx(ax), self.ty(ay), self.tx(bx), self.ty(by), self.tx(x), self.ty(y));
    }
    /// Chiude il contorno aperto con `mv`/`ln` orientandolo (pieno anche se specchiato).
    fn cl(&mut self) {
        self.p.close_oriented(false);
    }
    fn tint(&self, rgb: u32) -> u32 {
        if self.fog_t > 0 {
            mix(rgb, self.fog, self.fog_t)
        } else {
            rgb
        }
    }
    /// Riempie le forme accumulate e svuota il tracciato.
    fn go(&mut self, rgb: u32, a: u8) {
        let rgb = self.tint(rgb);
        let a = if self.alpha < 255 { (a as u32 * self.alpha / 255) as u8 } else { a };
        let mut c = Clip { s: &mut *self.s, r: self.clip };
        if !self.p.is_empty() {
            self.p.fill(&mut c, rgb, a);
            self.p.clear();
        }
        // Stili retro con vertici agganciati: anche le forme veloci vanno ai pixel interi.
        if c.snap() {
            let r = |v: f32| (v + 0.5) as i32 as f32;
            for sp in &mut self.rects[..self.nr] {
                *sp = match *sp {
                    Span::Rect(x0, y0, x1, y1, k) => Span::Rect(r(x0), r(y0), r(x1), r(y1), k),
                    Span::Ell(cx, cy, rx, ry) => Span::Ell(r(cx), r(cy), r(rx).max(0.5), r(ry).max(0.5)),
                    Span::Quad(q) => Span::Quad(q.map(|(x, y)| (r(x), r(y)))),
                };
            }
        }
        for sp in &self.rects[..self.nr] {
            match *sp {
                Span::Rect(x0, y0, x1, y1, r) => aa_rrect(&mut c, x0, y0, x1, y1, r, rgb, a),
                Span::Ell(cx, cy, rx, ry) => aa_spans(&mut c, cy - ry, cy + ry, rgb, a, |sy| {
                    let t = (sy - cy) / ry;
                    let hw = rx * fsqrt(1.0 - t * t);
                    (cx - hw, cx + hw)
                }),
                Span::Quad(q) => {
                    let (y0, y1) = q.iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.1), b.max(p.1)));
                    aa_spans(&mut c, y0, y1, rgb, a, |sy| {
                        let (mut lo, mut hi) = (f32::MAX, f32::MIN);
                        for k in 0..4 {
                            let (p, r) = (q[k], q[(k + 1) % 4]);
                            if (p.1 <= sy) != (r.1 <= sy) {
                                let x = p.0 + (sy - p.1) / (r.1 - p.1) * (r.0 - p.0);
                                (lo, hi) = (lo.min(x), hi.max(x));
                            }
                        }
                        if lo > hi {
                            (0.0, 0.0)
                        } else {
                            (lo, hi)
                        }
                    })
                }
            }
        }
        self.nr = 0;
    }
    /// Rettangolo opaco senza antialiasing (sfondi delle celle).
    fn fr(&mut self, x: f32, y: f32, w: f32, h: f32, rgb: u32) {
        let (x0, x1) = (self.tx(x) + 0.5, self.tx(x + w) + 0.5);
        let (y0, y1) = (self.ty(y) + 0.5, self.ty(y + h) + 0.5);
        let rgb = self.tint(rgb);
        let mut c = Clip { s: &mut *self.s, r: self.clip };
        let (x, y, w, h) = (x0.min(x1) as i32, y0.min(y1) as i32, (x1 - x0).abs() as i32, (y1 - y0).abs() as i32);
        if self.alpha >= 255 {
            return c.fill_rect(x, y, w, h, rgb);
        }
        for yy in y.max(c.r[1])..(y + h).min(c.r[3]) {
            for xx in x.max(c.r[0])..(x + w).min(c.r[2]) {
                c.s.blend(xx, yy, rgb, self.alpha as u8);
            }
        }
    }
    fn bg(&mut self, rgb: u32) {
        self.fr(0.0, 0.0, 16.0, 16.0, rgb);
    }
}

// ---------------------------------------------------------------- testo e forme semplici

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

/// Testo con ombra morbida (titoli e dialoghi su sfondi chiari o scuri).
pub fn text_shadow<S: Surface + ?Sized>(s: &mut S, x: i32, y: i32, size: i32, txt: &str, rgb: u32) -> i32 {
    let d = (size / 14).max(1);
    Ink { s: &mut *s, rgb: 0x000000 }.vtext(x + d, y + d, size, txt, Tok::T3);
    text(s, x, y, size, txt, rgb)
}

/// Rettangolo con angoli arrotondati, opacità `a`.
pub fn round_rect<S: Surface + ?Sized>(s: &mut S, x: i32, y: i32, w: i32, h: i32, r: i32, rgb: u32, a: u8) {
    let mut p = Path::new();
    p.round_rect(x as f32, y as f32, w as f32, h as f32, r as f32, false);
    p.fill(s, rgb, a);
}

/// Rettangolo arrotondato con sfumatura verticale da `top` a `bot`, opacità `a`: righe piene
/// con bordi frazionari, senza tracciato (veloce anche per finestre grandi).
pub fn gradient_rect<S: Surface + ?Sized>(s: &mut S, x: i32, y: i32, w: i32, h: i32, r: i32, top: u32, bot: u32, a: u8) {
    let rf = (r as f32).min(w as f32 / 2.0).min(h as f32 / 2.0);
    let y0 = y.max(0);
    let y1 = (y + h).min(s.height());
    for yy in y0..y1 {
        let fy = (yy - y) as f32 + 0.5;
        let d = if fy < rf {
            rf - fy
        } else if fy > h as f32 - rf {
            fy - (h as f32 - rf)
        } else {
            0.0
        };
        let inset = if d > 0.0 { rf - sqrt((rf * rf - d * d).max(0.0)) } else { 0.0 };
        let (xa, xb) = (x as f32 + inset, (x + w) as f32 - inset);
        let c = mix(top, bot, ((yy - y) * 255 / h.max(1)) as u32);
        let (ia, ib) = (xa as i32 + 1, xb as i32);
        let edge = |s: &mut S, px: i32, cov: f32| {
            if px >= 0 && px < s.width() && cov > 0.0 {
                s.blend(px, yy, c, (cov * a as f32) as u8);
            }
        };
        edge(s, ia - 1, ia as f32 - xa);
        edge(s, ib, xb - ib as f32);
        if a == 255 {
            s.fill_rect(ia, yy, ib - ia, 1, c);
        } else {
            for px in ia.max(0)..ib.min(s.width()) {
                s.blend(px, yy, c, a);
            }
        }
    }
}

/// Rettangolo a coordinate frazionarie con copertura esatta ai bordi (senza tracciato).
fn aa_rect<S: Surface + ?Sized>(s: &mut S, x0: f32, y0: f32, x1: f32, y1: f32, rgb: u32, a: u8) {
    let (w, h) = (s.width(), s.height());
    let (cx0, cy0) = ((x0.max(0.0)) as i32, (y0.max(0.0)) as i32);
    let (cx1, cy1) = (((x1 + 1.0) as i32).min(w), ((y1 + 1.0) as i32).min(h));
    let cov = |p: i32, lo: f32, hi: f32| ((p + 1) as f32).min(hi) - (p as f32).max(lo);
    for y in cy0..cy1 {
        let vy = cov(y, y0, y1);
        if vy <= 0.0 {
            continue;
        }
        for x in cx0..cx1 {
            let v = cov(x, x0, x1).min(1.0) * vy.min(1.0);
            if v > 0.0 {
                let al = (v * a as f32 + 0.5) as u32;
                if al > 0 {
                    s.blend(x, y, rgb, al.min(255) as u8);
                }
            }
        }
    }
}

/// Forma semplice in pixel, riempita per righe.
#[derive(Clone, Copy)]
enum Span {
    /// x0, y0, x1, y1, raggio degli angoli.
    Rect(f32, f32, f32, f32, f32),
    /// Centro e raggi.
    Ell(f32, f32, f32, f32),
    /// Quadrilatero convesso (o triangolo con un punto ripetuto).
    Quad([(f32, f32); 4]),
}

/// Rettangolo arrotondato per righe.
fn aa_rrect<S: Surface + ?Sized>(s: &mut S, x0: f32, y0: f32, x1: f32, y1: f32, r: f32, rgb: u32, a: u8) {
    let r = r.min((x1 - x0) / 2.0).min((y1 - y0) / 2.0);
    if r < 0.3 {
        return aa_rect(s, x0, y0, x1, y1, rgb, a);
    }
    aa_spans(s, y0, y1, rgb, a, |sy| {
        let d = if sy < y0 + r {
            y0 + r - sy
        } else if sy > y1 - r {
            sy - (y1 - r)
        } else {
            0.0
        };
        let ins = if d > 0.0 { r - fsqrt(r * r - d * d) } else { 0.0 };
        (x0 + ins, x1 - ins)
    });
}

/// Forma convessa data per righe: `span(y)` = estremi x alla quota y. Quattro sotto-righe per
/// pixel per l'antialiasing verticale, bordi orizzontali frazionari esatti.
fn aa_spans<S: Surface + ?Sized>(s: &mut S, y0: f32, y1: f32, rgb: u32, a: u8, span: impl Fn(f32) -> (f32, f32)) {
    let (w, h) = (s.width(), s.height());
    for y in (y0.max(0.0) as i32)..((y1 as i32 + 1).min(h)) {
        let mut sp = [(0f32, 0f32); 4];
        let mut n = 0;
        for k in 0..4 {
            let sy = y as f32 + (k as f32 + 0.5) / 4.0;
            if sy >= y0 && sy <= y1 {
                sp[n] = span(sy);
                n += 1;
            }
        }
        if n == 0 {
            continue;
        }
        let sp = &sp[..n];
        let (mut lo, mut ilo, mut hi, mut ihi) = (f32::MAX, f32::MIN, f32::MIN, f32::MAX);
        for &(p, q) in sp {
            (lo, ilo, hi, ihi) = (lo.min(p), ilo.max(p), hi.max(q), ihi.min(q));
        }
        let (px0, px1) = (lo.max(0.0) as i32, (hi as i32 + 1).min(w));
        let full0 = (ilo as i32 + 1).max(px0).min(px1);
        let full1 = (ihi as i32).max(full0).min(px1);
        let edge = |s: &mut S, px: i32| {
            let (pl, pr) = (px as f32, px as f32 + 1.0);
            let v = sp.iter().map(|&(p, q)| (pr.min(q) - pl.max(p)).clamp(0.0, 1.0)).sum::<f32>() / 4.0;
            let al = (v * a as f32 + 0.5) as u32;
            if al > 0 {
                s.blend(px, y, rgb, al.min(255) as u8);
            }
        };
        for px in px0..full0 {
            edge(s, px);
        }
        // Interno pieno: una corsa sola.
        let al = (n as u32 * a as u32 + 2) / 4;
        if al == 255 {
            s.fill_rect(full0, y, full1 - full0, 1, rgb);
        } else if al > 0 {
            for px in full0..full1 {
                s.blend(px, y, rgb, al as u8);
            }
        }
        for px in full1..px1 {
            edge(s, px);
        }
    }
}

/// Cornice arrotondata spessa `t` px.
fn ring<S: Surface + ?Sized>(s: &mut S, x: f32, y: f32, w: f32, h: f32, r: f32, t: f32, rgb: u32, a: u8) {
    let mut p = Path::new();
    p.round_rect(x, y, w, h, r, false);
    p.round_rect(x + t, y + t, w - 2.0 * t, h - 2.0 * t, (r - t).max(0.0), true);
    p.fill(s, rgb, a);
}

// ---------------------------------------------------------------- tile

/// Vicinato di una tile nella mappa: cosa c'è sotto una porta, ponte verticale.
#[derive(Clone, Copy, Default)]
struct Ctx<'a> {
    under: Option<(&'a str, u32)>,
    vert: bool,
}

/// Colore base di una tile: quello del progetto (se diverso da 0) o quello del preset.
fn base_color(art: &str, color: u32) -> u32 {
    if color != 0 {
        color
    } else {
        crate::presets::tile_art(art).map(|t| t.color).unwrap_or(0x808080)
    }
}

/// Disegna l'arte `art` nella cella corrente di `g` (16 unità).
fn draw_art<S: Surface + ?Sized>(g: &mut G<S>, art: &str, c: u32, hv: u32, f: u32, cx: Ctx) {
    match art {
        "erba" => grass(g, c, hv),
        "sentiero" => path_tile(g, c, hv),
        "erba_alta" => tall_grass(g, c, hv, f),
        "fiori" => {
            grass(g, c, hv);
            flowers(g, hv, f);
        }
        "sabbia" => sand(g, c, hv),
        "acqua" => water(g, c, hv, f),
        "ponte" => bridge(g, c, hv, f, cx.vert),
        "albero" => {
            grass(g, GRASS, hv);
            tree(g, [c, lt(c, 14), dk(c, 14)][hv as usize % 3], 0.0, 0.0, 1.0);
        }
        "montagna" => {
            grass(g, GRASS, hv);
            mountain(g, c, hv);
        }
        "muro" => bricks(g, c, hv),
        "pavimento" => flagstones(g, c, hv),
        "legno" => planks(g, c, hv),
        "porta" => door(g, c, hv, cx.under),
        "tavolo" => {
            planks(g, FLOOR, hv);
            table(g, c);
        }
        "letto" => {
            planks(g, FLOOR, hv);
            bed(g, c);
        }
        "scaffale" => shelf(g, c, hv),
        "lava" => lava(g, c, hv, f),
        "cristallo" => {
            stone(g, STONE, hv);
            crystals(g, c, f, 0.0, 15.0, 1.0);
        }
        "grotta" => stone(g, c, hv),
        "neve" => snow(g, c, hv),
        "palude" => swamp(g, c, hv),
        "tetto" => roof(g, c, 0.0, 16.0),
        "casa" => facade(g, c, true),
        "pozzo" => {
            grass(g, GRASS, hv);
            well(g, c, 8.0, 13.5, 1.0);
        }
        "asfalto" | "traguardo" | "turbo" | "rampa" | "scatola" | "ghiaccio" | "barriera" | "cordolo" => race_tile(g, art, c, hv, f),
        _ => g.bg(c),
    }
}

/// Tile delle corse (race.rs): strada, traguardo a scacchi, turbo, rampa, scatola, ghiaccio,
/// barriera, cordolo.
fn race_tile<S: Surface + ?Sized>(g: &mut G<S>, art: &str, c: u32, h: u32, f: u32) {
    let asphalt = |g: &mut G<S>, c: u32| {
        g.bg(c);
        for i in 0..3 {
            let (x, y) = pt(h, i, 1.0, 15.0);
            g.r(x, y, 1.2, 1.0, 0.3);
        }
        g.go(lt(c, 14), 140);
        let (x, y) = pt(h, 7, 2.0, 14.0);
        g.r(x, y, 1.4, 0.9, 0.3);
        g.go(dk(c, 14), 150);
    };
    match art {
        "asfalto" => asphalt(g, c),
        "traguardo" => {
            g.bg(c);
            for j in 0..4 {
                for i in 0..4 {
                    if (i + j) % 2 == 0 {
                        g.r(i as f32 * 4.0, j as f32 * 4.0, 4.0, 4.0, 0.0);
                    }
                }
            }
            g.go(0x1A1C22, 255);
        }
        "turbo" => {
            asphalt(g, 0x56585F);
            g.r(1.0, 1.0, 14.0, 14.0, 2.0);
            g.go(dk(c, 30), 255);
            let pulse = (f / 4 % 3) as f32;
            for k in 0..3 {
                let y = 11.5 - k as f32 * 4.0;
                g.pg(&[(3.0, y + 2.5), (8.0, y - 1.5), (13.0, y + 2.5), (13.0, y + 4.5), (8.0, y + 0.5), (3.0, y + 4.5)]);
                g.go(if k as f32 == pulse { 0xFFF6B0 } else { lt(c, 30) }, 255);
            }
        }
        "rampa" => {
            g.bg(c);
            for k in 0..4 {
                g.r(0.0, k as f32 * 4.0 + 3.2, 16.0, 0.8, 0.0);
            }
            g.go(dk(c, 40), 255);
            for k in 0..4 {
                g.pg(&[(k as f32 * 4.0, 0.0), (k as f32 * 4.0 + 2.0, 0.0), (k as f32 * 4.0 + 4.0, 2.0), (k as f32 * 4.0 + 2.0, 2.0)]);
            }
            g.go(0xF2C230, 255);
        }
        "scatola" => {
            asphalt(g, 0x56585F);
            g.r(3.0, 3.0, 10.0, 10.0, 2.0);
            g.go(c, 230);
            g.r(4.5, 4.5, 7.0, 7.0, 1.5);
            g.go(lt(c, 40), 255);
            g.r(7.2, 9.6, 1.6, 1.6, 0.8);
            g.mv(5.8, 6.8);
            g.qu(5.8, 5.0, 8.0, 5.0);
            g.qu(10.2, 5.0, 10.2, 6.6);
            g.qu(10.2, 7.6, 8.8, 8.0);
            g.ln(8.8, 9.0);
            g.ln(7.2, 9.0);
            g.ln(7.2, 7.4);
            g.qu(8.6, 7.0, 8.6, 6.6);
            g.qu(8.6, 6.3, 8.0, 6.3);
            g.qu(7.4, 6.3, 7.4, 6.8);
            g.cl();
            g.go(dk(c, 60), 255);
        }
        "ghiaccio" => {
            g.bg(c);
            let (x, y) = pt(h, 1, 2.0, 10.0);
            g.rb(&[(x, y), (x + 4.0, y + 1.5), (x + 6.0, y + 4.0)], 0.6);
            g.go(0xFFFFFF, 170);
            let (x, y) = pt(h, 4, 3.0, 12.0);
            g.rb(&[(x, y), (x + 3.0, y - 1.0)], 0.5);
            g.go(dk(c, 20), 120);
        }
        "barriera" => {
            g.bg(dk(c, 55));
            for k in 0..4 {
                let x = k as f32 * 4.0;
                g.r(x + 0.3, 0.3, 3.4, 15.4, 1.6);
                g.go(if (k + h as usize) % 2 == 0 { c } else { 0xF2F2F2 }, 255);
            }
            g.r(0.0, 7.2, 16.0, 1.6, 0.0);
            g.go(dk(c, 70), 200);
        }
        "cordolo" => {
            g.bg(0xF2F2F2);
            for k in -2..4 {
                let x = k as f32 * 8.0;
                g.pg(&[(x, 16.0), (x + 4.0, 16.0), (x + 12.0, 0.0), (x + 8.0, 0.0)]);
            }
            g.go(c, 255);
        }
        _ => g.bg(c),
    }
}

fn grass<S: Surface + ?Sized>(g: &mut G<S>, c: u32, h: u32) {
    g.bg(c);
    let (x, y) = pt(h, 0, 3.0, 13.0);
    g.e(x, y, 3.8, 2.0);
    g.go(lt(c, 26), 110);
    let (x, y) = pt(h, 2, 4.0, 12.0);
    g.e(x, y, 3.0, 1.6);
    g.go(dk(c, 26), 90);
    let n = 2 + (h & 1);
    for i in 0..n {
        let (x, y) = pt(h, 3 + i, 2.5, 13.5);
        g.bl(x - 0.5, y, x - 1.6, y - 2.6, 0.9);
        g.bl(x, y, x + 0.1, y - 3.2, 1.0);
        g.bl(x + 0.5, y, x + 1.6, y - 2.3, 0.9);
    }
    g.go(dk(c, 70), 200);
    for i in 0..n {
        let (x, y) = pt(h, 3 + i, 2.5, 13.5);
        g.bl(x + 0.3, y - 0.3, x + 0.5, y - 2.8, 0.6);
    }
    g.go(lt(c, 70), 170);
}

/// Erba alta (incontri del preset `mostri`): due file di ciuffi fitti che ondeggiano.
fn tall_grass<S: Surface + ?Sized>(g: &mut G<S>, c: u32, h: u32, f: u32) {
    g.bg(dk(c, 18));
    let sway = sin(f as f32 * 0.06 + (h & 7) as f32) * 0.7;
    for row in 0..2 {
        let y = 8.5 + row as f32 * 7.0;
        let o = row as f32 * 2.0;
        for i in 0..4 {
            let x = 1.0 + o + i as f32 * 4.0;
            g.bl(x, y, x - 1.2 + sway, y - 8.0, 2.4);
            g.bl(x + 1.8, y, x + 2.6 + sway, y - 7.0, 2.2);
        }
        g.go(dk(c, 45), 255);
        for i in 0..4 {
            let x = 1.4 + o + i as f32 * 4.0;
            g.bl(x, y - 0.5, x - 0.8 + sway, y - 7.0, 1.4);
            g.bl(x + 1.8, y - 0.5, x + 2.3 + sway, y - 6.0, 1.2);
        }
        g.go(if row == 0 { c } else { lt(c, 22) }, 255);
    }
}

fn flowers<S: Surface + ?Sized>(g: &mut G<S>, h: u32, f: u32) {
    // Al vento: le corolle oscillano piano, ognuna con la sua fase (ferme se `f` = 0).
    let sway = |i: u32| if f == 0 { 0.0 } else { sin(f as f32 * 0.05 + rnd(h, 40 + i) * TAU) * 0.6 };
    let at = |i: u32| {
        let (x, y) = pt(h, 10 + i, 3.0, 12.5);
        (x + sway(i), y)
    };
    for i in 0..3 {
        let (x, y) = at(i);
        g.bl(x + 0.3 - sway(i), y + 2.8, x, y + 0.6, 0.6);
    }
    g.go(dk(GRASS, 80), 220);
    // Due colori di petali per tile (pochi riempimenti).
    for k in 0..2 {
        for i in (k..3).step_by(2) {
            let (x, y) = at(i);
            for j in 0..5 {
                let a = j as f32 * TAU / 5.0 - PI / 2.0;
                g.e(x + 1.15 * cos(a), y + 1.15 * sin(a), 0.95, 0.95);
            }
        }
        g.go(PETALS[(hash(h as i32, k as i32, 3) % 5) as usize], 255);
    }
    for i in 0..3 {
        let (x, y) = at(i);
        g.e(x, y, 0.7, 0.7);
    }
    g.go(0xF5B82E, 255);
}

fn path_tile<S: Surface + ?Sized>(g: &mut G<S>, c: u32, h: u32) {
    g.bg(c);
    let (x, y) = pt(h, 0, 4.0, 12.0);
    g.e(x, y, 4.0, 2.5);
    g.go(lt(c, 30), 90);
    for i in 0..4 {
        let (x, y) = pt(h, 1 + i, 2.0, 14.0);
        let r = 0.7 + rnd(h, 20 + i) * 0.8;
        g.e(x, y + 0.35, r, r * 0.7);
    }
    g.go(dk(c, 70), 160);
    for i in 0..4 {
        let (x, y) = pt(h, 1 + i, 2.0, 14.0);
        let r = 0.7 + rnd(h, 20 + i) * 0.8;
        g.e(x, y, r, r * 0.65);
    }
    g.go(lt(c, 55), 230);
}

fn sand<S: Surface + ?Sized>(g: &mut G<S>, c: u32, h: u32) {
    g.bg(c);
    for i in 0..2 {
        let (x, y) = pt(h, i, 4.0, 12.0);
        g.rb(&[(x - 3.5, y), (x - 1.5, y - 0.8), (x + 0.5, y), (x + 2.5, y - 0.8)], 0.7);
    }
    g.go(dk(c, 45), 120);
    for i in 0..6 {
        let (x, y) = pt(h, 4 + i, 1.5, 14.5);
        g.e(x, y, 0.45, 0.45);
    }
    g.go(dk(c, 60), 150);
}

fn water<S: Surface + ?Sized>(g: &mut G<S>, c: u32, h: u32, f: u32) {
    g.bg(c);
    let (x, y) = pt(h, 0, 4.0, 12.0);
    g.e(x, y, 4.5, 2.6);
    g.go(dk(c, 30), 70);
    for i in 0..3 {
        let (x, y) = pt(h, 2 + i, 3.5, 12.5);
        let ph = f as f32 * 0.07 + rnd(h, 9 + i) * TAU;
        let dx = sin(ph) * 1.4;
        let a = (110.0 + 90.0 * sin(ph * 0.5 + 1.0)) as u8;
        g.rb(&[(x - 2.2 + dx, y), (x - 1.1 + dx, y - 0.75), (x + dx, y), (x + 1.1 + dx, y - 0.75), (x + 2.2 + dx, y)], 0.75);
        g.go(lt(c, 110), a);
    }
    if (f / 5).wrapping_add(h) % 9 == 0 {
        let (x, y) = pt(h, 7, 3.0, 13.0);
        g.r(x - 1.3, y - 0.22, 2.6, 0.45, 0.0);
        g.r(x - 0.22, y - 1.3, 0.45, 2.6, 0.0);
        g.go(WHITE, 230);
    }
}

fn bridge<S: Surface + ?Sized>(g: &mut G<S>, c: u32, h: u32, f: u32, vert: bool) {
    water(g, WATER, h, f);
    bridge_deck(g, c, vert);
}

/// Assi del ponte senza l'acqua sotto (anche per il livello sopra).
fn bridge_deck<S: Surface + ?Sized>(g: &mut G<S>, c: u32, vert: bool) {
    // Assi perpendicolari al cammino: `vert` = si cammina su e giù.
    let rr = |g: &mut G<S>, a: f32, b: f32, w: f32, hh: f32, r: f32| if vert { g.r(b, a, hh, w, r) } else { g.r(a, b, w, hh, r) };
    rr(g, 0.0, 2.5, 16.0, 12.0, 0.0);
    g.go(0x000000, 70);
    for k in 0..2 {
        for i in (k..5).step_by(2) {
            rr(g, i as f32 * 3.2 + 0.15, 1.5, 2.9, 13.0, 0.6);
        }
        g.go(if k == 0 { c } else { lt(c, 18) }, 255);
    }
    for i in 0..5 {
        rr(g, i as f32 * 3.2 + 0.15, 1.5, 2.9, 0.8, 0.4);
    }
    g.go(lt(c, 60), 170);
    for i in 0..5 {
        let x = i as f32 * 3.2 + 1.6;
        rr(g, x - 0.3, 3.0, 0.6, 0.6, 0.3);
        rr(g, x - 0.3, 12.0, 0.6, 0.6, 0.3);
    }
    g.go(dk(c, 120), 220);
    rr(g, 0.0, 0.5, 16.0, 1.8, 0.6);
    rr(g, 0.0, 13.7, 16.0, 1.8, 0.6);
    g.go(dk(c, 45), 255);
}

/// Albero tondo con ombra e tronco. (x, y) sposta, `s` scala (per i fondali).
fn tree<S: Surface + ?Sized>(g: &mut G<S>, c: u32, x: f32, y: f32, s: f32) {
    let p = |a: f32, b: f32| (x + 8.0 + (a - 8.0) * s, y + b * s);
    let (sx, sy) = p(8.5, 13.6);
    g.e(sx, sy, 6.2 * s, 1.9 * s);
    g.go(0x000000, 70);
    let (tx, ty) = p(6.9, 8.5);
    g.r(tx, ty, 2.4 * s, 5.4 * s, 1.0 * s);
    g.go(TRUNK, 255);
    let (tx, ty) = p(8.1, 8.5);
    g.r(tx, ty, 1.2 * s, 5.4 * s, 0.6 * s);
    g.go(dk(TRUNK, 60), 255);
    let (a, b) = p(8.0, 7.2);
    g.e(a, b, 6.6 * s, 5.8 * s);
    g.go(dk(c, 70), 255);
    for &(cx, cy, r) in &[(5.4, 7.0, 3.8), (10.6, 7.0, 3.8), (8.0, 4.6, 4.4), (8.0, 8.2, 3.9)] {
        let (a, b) = p(cx, cy);
        g.e(a, b, r * s, r * 0.92 * s);
    }
    g.go(c, 255);
    for &(cx, cy, r) in &[(6.4, 4.6, 2.3), (4.4, 6.6, 1.4), (9.6, 3.6, 1.3)] {
        let (a, b) = p(cx, cy);
        g.e(a, b, r * s, r * 0.85 * s);
    }
    g.go(lt(c, 55), 200);
    let (a, b) = p(10.3, 9.6);
    g.e(a, b, 3.3 * s, 1.6 * s);
    g.go(dk(c, 40), 120);
}

fn mountain<S: Surface + ?Sized>(g: &mut G<S>, c: u32, h: u32) {
    let t = 1.0 + rnd(h, 1) * 1.5;
    g.pg(&[(0.3, 15.5), (3.6, 7.5 + t), (7.0, 15.5)]);
    g.go(dk(c, 40), 255);
    g.pg(&[(0.8, 15.5), (7.6, 1.2), (8.6, 15.5)]);
    g.go(lt(c, 22), 255);
    g.pg(&[(7.6, 1.2), (15.7, 15.5), (8.6, 15.5)]);
    g.go(dk(c, 45), 255);
    g.rb(&[(7.6, 6.0), (6.6, 9.0), (7.2, 12.0)], 0.6);
    g.go(dk(c, 30), 150);
    g.pg(&[(7.6, 1.2), (10.0, 5.4), (9.0, 4.9), (8.2, 6.0), (7.2, 4.8), (6.2, 5.9), (5.4, 5.2)]);
    g.go(0xF4F6FA, 255);
    g.pg(&[(7.6, 1.2), (10.0, 5.4), (9.0, 4.9), (8.2, 6.0), (8.0, 1.8)]);
    g.go(0xB9C6DC, 255);
    g.r(0.5, 15.2, 15.0, 0.8, 0.0);
    g.go(0x000000, 50);
}

fn bricks<S: Surface + ?Sized>(g: &mut G<S>, c: u32, h: u32) {
    g.bg(dk(c, 70));
    // Mattoni: (x, y) per indice, tre sfumature raggruppate in tre riempimenti.
    let at = |k: i32| ((if (k / 3) % 2 == 0 { 0.0 } else { -4.0 }) + (k % 3) as f32 * 8.0, (k / 3) as f32 * 4.0);
    for v in 0..3 {
        for k in (0..12).filter(|&k| hash(h as i32, k, 5) % 3 == v) {
            let (x, y) = at(k);
            g.r(x + 0.45, y + 0.45, 7.1, 3.1, 0.7);
        }
        g.go([c, lt(c, 12), dk(c, 12)][v as usize], 255);
    }
    for k in 0..12 {
        let (x, y) = at(k);
        g.r(x + 0.9, y + 0.6, 6.2, 0.8, 0.4);
    }
    g.go(lt(c, 70), 120);
    for k in 0..12 {
        let (x, y) = at(k);
        g.r(x + 0.45, y + 2.8, 7.1, 0.75, 0.35);
    }
    g.go(dk(c, 40), 140);
}

fn flagstones<S: Surface + ?Sized>(g: &mut G<S>, c: u32, h: u32) {
    g.bg(dk(c, 55));
    let at = |i: i32| ((i % 2) as f32 * 8.0, (i / 2) as f32 * 8.0);
    for v in 0..2 {
        for i in (0..4).filter(|&i| (hash(h as i32, i, 9) & 1) as i32 == v) {
            let (x, y) = at(i);
            g.r(x + 0.4, y + 0.4, 7.2, 7.2, 1.2);
        }
        g.go(if v == 0 { c } else { lt(c, 22) }, 255);
    }
    for i in 0..4 {
        let (x, y) = at(i);
        g.r(x + 0.9, y + 0.8, 6.2, 1.0, 0.5);
    }
    g.go(lt(c, 80), 90);
    for i in 0..4 {
        let (x, y) = at(i);
        g.r(x + 0.9, y + 6.2, 6.2, 1.0, 0.5);
    }
    g.go(dk(c, 30), 90);
    if h % 5 == 0 {
        g.rb(&[(2.0, 3.0), (3.5, 4.5), (3.0, 6.0)], 0.4);
        g.go(dk(c, 70), 140);
    }
}

fn planks<S: Surface + ?Sized>(g: &mut G<S>, c: u32, h: u32) {
    g.bg(dk(c, 70));
    // Otto assi (due per fila, giunta sfalsata), tre sfumature.
    let at = |k: i32| {
        let cut = 3.0 + (hash(h as i32, k / 2, 2) % 10) as f32;
        let (x0, x1) = if k % 2 == 0 { (-1.0, cut) } else { (cut, 17.0) };
        (x0, x1, (k / 2) as f32 * 4.0)
    };
    for v in 0..3 {
        for k in (0..8).filter(|&k| hash(h as i32, k, 4) % 3 == v) {
            let (x0, x1, y) = at(k);
            g.r(x0 + 0.25, y + 0.3, x1 - x0 - 0.5, 3.4, 0.5);
        }
        g.go([c, lt(c, 14), dk(c, 14)][v as usize], 255);
    }
    for row in 0..4 {
        let y = row as f32 * 4.0;
        g.rb(&[(1.0, y + 1.4), (5.0, y + 1.2), (9.0, y + 1.7), (14.0, y + 1.4)], 0.35);
    }
    g.go(dk(c, 40), 90);
    for row in 0..4 {
        g.r(0.0, row as f32 * 4.0 + 0.3, 16.0, 0.6, 0.0);
    }
    g.go(lt(c, 60), 90);
}

fn door<S: Surface + ?Sized>(g: &mut G<S>, c: u32, h: u32, under: Option<(&str, u32)>) {
    match under {
        Some(("muro", wc)) => bricks(g, wc, h),
        Some(("grotta", wc)) => stone(g, wc, h),
        Some(("casa", wc)) => facade(g, wc, false),
        _ => facade(g, FACADE, false),
    }
    // Arco di pietra, battente in assi, ferri e maniglia.
    let arch = |g: &mut G<S>, x0: f32, x1: f32, top: f32| {
        g.mv(x0, 16.0);
        g.ln(x0, top + (x1 - x0) / 2.0);
        g.cu(x0, top, x1, top, x1, top + (x1 - x0) / 2.0);
        g.ln(x1, 16.0);
        g.cl();
    };
    arch(g, 2.0, 14.0, 1.0);
    g.go(0x8A8F9C, 255);
    arch(g, 3.4, 12.6, 2.4);
    g.go(c, 255);
    for x in [5.6, 8.0, 10.4] {
        g.r(x - 0.25, 3.0, 0.5, 13.0, 0.2);
    }
    g.go(dk(c, 60), 200);
    g.r(3.4, 7.2, 9.2, 1.1, 0.3);
    g.r(3.4, 12.2, 9.2, 1.1, 0.3);
    g.go(0x3A3440, 230);
    g.e(10.8, 10.2, 0.8, 0.8);
    g.go(GOLD, 255);
    g.r(3.8, 4.0, 2.0, 12.0, 0.8);
    g.go(lt(c, 40), 70);
    g.r(1.5, 15.0, 13.0, 1.0, 0.4);
    g.go(0xB8BCC6, 255);
}

fn table<S: Surface + ?Sized>(g: &mut G<S>, c: u32) {
    g.r(1.8, 6.0, 13.6, 9.2, 2.0);
    g.go(0x000000, 70);
    g.r(2.2, 9.0, 1.8, 6.0, 0.6);
    g.r(12.0, 9.0, 1.8, 6.0, 0.6);
    g.go(dk(c, 60), 255);
    g.r(1.0, 3.0, 14.0, 8.5, 1.6);
    g.go(dk(c, 30), 255);
    g.r(1.0, 2.6, 14.0, 7.2, 1.6);
    g.go(c, 255);
    g.r(1.8, 3.2, 12.4, 1.2, 0.6);
    g.go(lt(c, 60), 120);
    g.e(10.5, 5.6, 1.6, 1.2);
    g.go(WHITE, 240);
    g.e(10.5, 5.4, 1.0, 0.6);
    g.go(0x7A4A2A, 255);
    g.r(3.0, 4.5, 4.5, 3.0, 0.5);
    g.go(0xF2E6C8, 255);
}

fn bed<S: Surface + ?Sized>(g: &mut G<S>, c: u32) {
    g.r(2.4, 1.6, 12.4, 14.2, 1.8);
    g.go(0x000000, 70);
    g.r(2.0, 0.4, 12.0, 15.2, 1.6);
    g.go(TRUNK, 255);
    g.r(2.0, 0.4, 12.0, 2.8, 1.4);
    g.go(dk(TRUNK, 40), 255);
    g.r(3.0, 2.6, 10.0, 12.2, 1.4);
    g.go(0xF2EEE6, 255);
    g.r(4.2, 3.2, 7.6, 3.2, 1.5);
    g.go(WHITE, 255);
    g.r(4.2, 5.5, 7.6, 0.9, 0.4);
    g.go(0xC9C2D6, 200);
    g.r(3.0, 7.4, 10.0, 7.4, 1.4);
    g.go(c, 255);
    g.r(3.0, 7.4, 10.0, 1.6, 0.8);
    g.go(lt(c, 55), 255);
    g.r(9.5, 9.5, 3.5, 5.0, 1.0);
    g.go(dk(c, 35), 120);
}

fn shelf<S: Surface + ?Sized>(g: &mut G<S>, c: u32, h: u32) {
    g.bg(dk(c, 40));
    g.r(0.5, 0.3, 15.0, 15.4, 1.0);
    g.go(c, 255);
    g.r(1.6, 1.4, 12.8, 12.8, 0.4);
    g.go(dk(c, 110), 255);
    for row in 0..3 {
        let base = 5.2 + row as f32 * 4.6;
        let mut x = 1.8;
        let mut i = 0;
        while x < 13.6 {
            let k = hash(h as i32, row * 16 + i, 11);
            let w = 1.1 + (k % 4) as f32 * 0.3;
            let ht = 2.6 + ((k >> 4) % 4) as f32 * 0.35;
            if k % 7 != 0 {
                let col = BOOKS[(k >> 8) as usize % BOOKS.len()];
                g.r(x, base - ht, w.min(14.2 - x), ht, 0.3);
                g.go(col, 255);
                g.r(x, base - ht + 0.5, w.min(14.2 - x), 0.4, 0.0);
                g.go(lt(col, 90), 200);
            }
            x += w + 0.15;
            i += 1;
        }
        g.r(1.0, base, 14.0, 0.9, 0.3);
        g.go(lt(c, 25), 255);
    }
}

fn lava<S: Surface + ?Sized>(g: &mut G<S>, c: u32, h: u32, f: u32) {
    g.bg(c);
    // Correnti chiare che scorrono, poche zolle di crosta scura, bolle che scoppiano.
    let t = f as f32 * 0.06;
    for i in 0..3 {
        let (x, y) = pt(h, i, 2.0, 14.0);
        let d = sin(t + i as f32 * 2.0) * 1.2;
        g.rb(&[(x - 4.0 + d, y + 0.8), (x - 1.5 + d, y - 0.6), (x + 1.0 + d, y + 0.4), (x + 3.5 + d, y - 0.8)], 1.3);
    }
    g.go(0xFFC93A, 200);
    for i in 0..2 {
        let (x, y) = pt(h, 5 + i, 3.0, 13.0);
        let r = 1.4 + rnd(h, 30 + i) * 1.2;
        g.pg(&[(x - r, y), (x - r * 0.4, y - r * 0.7), (x + r * 0.7, y - r * 0.6), (x + r, y + 0.1), (x + r * 0.3, y + r * 0.6), (x - r * 0.6, y + r * 0.5)]);
    }
    g.go(0x4A1E14, 255);
    for i in 0..2 {
        let (x, y) = pt(h, 5 + i, 3.0, 13.0);
        let r = 1.4 + rnd(h, 30 + i) * 1.2;
        g.r(x - r * 0.5, y - r * 0.45, r * 0.8, 0.5, 0.25);
    }
    g.go(0x7A3A22, 255);
    // Pulsa: un velo chiaro che va e viene.
    if f > 0 {
        let k = 0.5 + 0.5 * sin(f as f32 * 0.07 + (h % 7) as f32 * 0.4);
        g.r(0.0, 0.0, 16.0, 16.0, 0.0);
        g.go(0xFFB347, (k * 70.0) as u8);
    }
    let ph = f.wrapping_add(h.wrapping_mul(13)) % 48;
    if ph < 16 {
        let (x, y) = pt(h, 9, 3.0, 13.0);
        let r = ph as f32 * 0.09 + 0.4;
        g.e(x, y, r, r);
        g.go(0xFFE58A, (230 - ph * 12) as u8);
    }
}

fn stone<S: Surface + ?Sized>(g: &mut G<S>, c: u32, h: u32) {
    g.bg(c);
    let (x, y) = pt(h, 0, 4.0, 12.0);
    g.e(x, y, 4.0, 3.0);
    g.go(lt(c, 20), 90);
    let (x, y) = pt(h, 1, 3.0, 13.0);
    g.rb(&[(x - 3.0, y - 1.0), (x - 1.0, y), (x + 0.5, y - 1.4), (x + 2.5, y - 0.6)], 0.45);
    g.go(dk(c, 80), 170);
    for i in 0..3 {
        let (x, y) = pt(h, 3 + i, 2.0, 14.0);
        g.e(x, y, 0.9, 0.6);
    }
    g.go(lt(c, 45), 200);
}

fn snow<S: Surface + ?Sized>(g: &mut G<S>, c: u32, h: u32) {
    g.bg(c);
    for i in 0..2 {
        let (x, y) = pt(h, i, 4.0, 12.0);
        g.e(x, y, 4.0, 1.8);
    }
    g.go(mix(c, 0x9FB6D8, 160), 110);
    for i in 0..4 {
        let (x, y) = pt(h, 3 + i, 1.5, 14.5);
        g.e(x, y, 0.4, 0.4);
    }
    g.go(WHITE, 255);
}

fn swamp<S: Surface + ?Sized>(g: &mut G<S>, c: u32, h: u32) {
    g.bg(c);
    let (x, y) = pt(h, 0, 5.0, 11.0);
    g.e(x, y, 4.6, 2.6);
    g.go(dk(c, 70), 220);
    g.e(x - 1.5, y - 0.8, 2.0, 0.6);
    g.go(lt(c, 60), 90);
    let (lx, ly) = pt(h, 1, 3.0, 13.0);
    g.e(lx, ly, 1.7, 1.2);
    g.go(0x6FA04A, 255);
    for i in 0..3 {
        let (x, y) = pt(h, 3 + i, 2.0, 14.0);
        g.bl(x, y, x - 0.6, y - 4.2, 0.7);
        g.bl(x + 0.6, y, x + 1.0, y - 3.4, 0.7);
    }
    g.go(0x3E5A22, 255);
    for i in 0..3 {
        let (x, y) = pt(h, 3 + i, 2.0, 14.0);
        g.r(x - 1.0, y - 4.8, 0.8, 1.8, 0.4);
    }
    g.go(0x6B4423, 255);
}

/// Tegole a squame da `y0` a `y1` (le file in basso coprono quelle in alto).
fn roof<S: Surface + ?Sized>(g: &mut G<S>, c: u32, y0: f32, y1: f32) {
    g.fr(0.0, y0, 16.0, y1 - y0, c);
    let rows = ((y1 - y0) / 4.0) as i32;
    // Bordo inferiore di ogni fila: una linea a squame (archi), poi i riflessi.
    let mut pts = [(0f32, 0f32); 21];
    for row in 0..rows {
        let y = y0 + row as f32 * 4.0;
        let off = if row % 2 == 0 { 0.0 } else { -2.0 };
        for i in 0..5 {
            let x = off + i as f32 * 4.0;
            for (j, &(dx, dy)) in [(0.0, 2.4), (0.7, 3.5), (2.0, 4.0), (3.3, 3.5)].iter().enumerate() {
                pts[i * 4 + j] = (x + dx, y + dy);
            }
        }
        pts[20] = (off + 20.0, y + 2.4);
        g.rb(&pts, 0.9);
    }
    g.go(dk(c, 75), 255);
    for row in 0..rows {
        let y = y0 + row as f32 * 4.0;
        let off = if row % 2 == 0 { 0.0 } else { -2.0 };
        for i in 0..5 {
            g.r(off + i as f32 * 4.0 + 0.8, y + 0.2, 2.4, 0.7, 0.0);
        }
    }
    g.go(lt(c, 60), 110);
}

fn facade<S: Surface + ?Sized>(g: &mut G<S>, c: u32, window: bool) {
    g.bg(c);
    g.r(0.0, 0.0, 16.0, 1.8, 0.0);
    g.r(0.0, 0.0, 1.2, 16.0, 0.0);
    g.r(14.8, 0.0, 1.2, 16.0, 0.0);
    g.go(0x6B4A2E, 255);
    g.r(0.0, 1.8, 16.0, 1.0, 0.0);
    g.go(0x000000, 50);
    g.r(0.0, 13.6, 16.0, 2.4, 0.0);
    g.go(0x8A8F9C, 255);
    g.r(0.0, 13.6, 16.0, 0.6, 0.0);
    g.go(lt(0x8A8F9C, 60), 255);
    if window {
        g.r(4.2, 3.8, 7.6, 7.0, 0.8);
        g.go(0x5A3D22, 255);
        g.r(5.0, 4.6, 6.0, 5.4, 0.4);
        g.go(0x7FB6E0, 255);
        g.pg(&[(5.0, 8.0), (8.4, 4.6), (10.2, 4.6), (5.0, 9.8)]);
        g.go(WHITE, 90);
        g.r(7.75, 4.6, 0.5, 5.4, 0.0);
        g.r(5.0, 7.05, 6.0, 0.5, 0.0);
        g.go(0x5A3D22, 255);
        g.r(3.8, 10.6, 8.4, 1.8, 0.6);
        g.go(0x7A4A2A, 255);
        for x in [5.0, 8.2, 11.2] {
            g.e(x, 10.4, 0.9, 0.8);
        }
        g.go(0xF26D8D, 255);
        for x in [6.6, 9.8] {
            g.e(x, 10.4, 0.9, 0.8);
        }
        g.go(0xFFD54A, 255);
    }
}

/// Pozzo: base in (x, y) del suolo, scala `s`.
fn well<S: Surface + ?Sized>(g: &mut G<S>, c: u32, x: f32, y: f32, s: f32) {
    g.e(x + 0.5 * s, y, 6.0 * s, 1.8 * s);
    g.go(0x000000, 70);
    g.r(x - 5.2 * s, y - 12.0 * s, 1.1 * s, 7.0 * s, 0.4);
    g.r(x + 4.1 * s, y - 12.0 * s, 1.1 * s, 7.0 * s, 0.4);
    g.go(TRUNK, 255);
    g.r(x - 5.2 * s, y - 6.6 * s, 10.4 * s, 6.4 * s, 2.0 * s);
    g.go(c, 255);
    for (i, yy) in [3.4, 5.4].iter().enumerate() {
        let o = if i == 0 { 0.0 } else { 1.6 };
        g.r(x - 5.2 * s, y - yy * s, 10.4 * s, 0.4 * s, 0.0);
        for k in 0..3 {
            g.r(x + (-3.4 + o + k as f32 * 3.4) * s, y - (yy + 2.0) * s, 0.4 * s, 2.0 * s, 0.0);
        }
    }
    g.go(dk(c, 60), 160);
    g.e(x, y - 6.6 * s, 5.2 * s, 1.9 * s);
    g.go(lt(c, 30), 255);
    g.e(x, y - 6.5 * s, 3.9 * s, 1.2 * s);
    g.go(0x1E3A5F, 255);
    g.r(x - 0.18 * s, y - 12.0 * s, 0.36 * s, 4.5 * s, 0.0);
    g.go(0xC9A66B, 255);
    g.pg(&[(x - 6.6 * s, y - 11.2 * s), (x, y - 14.8 * s), (x + 6.6 * s, y - 11.2 * s), (x + 6.0 * s, y - 10.2 * s), (x - 6.0 * s, y - 10.2 * s)]);
    g.go(0xA0402A, 255);
    g.pg(&[(x - 6.6 * s, y - 11.2 * s), (x, y - 14.8 * s), (x, y - 13.8 * s), (x - 6.0 * s, y - 10.6 * s)]);
    g.go(lt(0xA0402A, 50), 255);
}

/// Grappolo di cristalli con base in (x, y), scala `s`.
fn crystals<S: Surface + ?Sized>(g: &mut G<S>, c: u32, f: u32, x: f32, y: f32, s: f32) {
    let glow = 50.0 + 30.0 * sin(f as f32 * 0.08);
    g.e(x + 8.0 * s, y - 5.0 * s, 7.0 * s, 6.0 * s);
    g.go(c, glow as u8);
    g.e(x + 8.0 * s, y - 0.3 * s, 6.0 * s, 1.5 * s);
    g.go(0x000000, 60);
    // (centro x, altezza, larghezza, inclinazione)
    for &(cx, ht, w, tilt) in &[(4.8, 7.0, 2.2, -2.0), (11.4, 8.0, 2.4, 2.2), (8.0, 12.5, 3.0, 0.0)] {
        let p = |a: f32, b: f32| (x + (cx + a) * s, y - b * s);
        let (b0, b1, top) = (p(-w, 0.0), p(w, 0.0), p(tilt, ht));
        let (m0, m1) = (p(-w + tilt * 0.6, ht * 0.72), p(w + tilt * 0.6, ht * 0.72));
        let mid = p(tilt * 0.2, 0.0);
        g.pg(&[b0, m0, top, (mid.0 + tilt * 0.25 * s, top.1 + ht * 0.25 * s), mid]);
        g.go(lt(c, 70), 255);
        g.pg(&[mid, (mid.0 + tilt * 0.25 * s, top.1 + ht * 0.25 * s), top, m1, b1]);
        g.go(dk(c, 50), 255);
        g.rb(&[top, mid], 0.35 * s);
        g.go(WHITE, 130);
    }
    if (f / 6) % 5 == 0 {
        g.r(x + 6.8 * s, y - 10.2 * s, 2.4 * s, 0.4 * s, 0.0);
        g.r(x + 7.8 * s, y - 11.2 * s, 0.4 * s, 2.4 * s, 0.0);
        g.go(WHITE, 240);
    }
}

/// Disegna la tile `ch` del progetto nella cella (x, y) di lato `size`, senza uscire dalla
/// cella. `frame` anima acqua, lava e cristalli.
pub fn tile<S: Surface + ?Sized>(s: &mut S, p: &Project, ch: u8, x: i32, y: i32, size: i32, frame: u32) {
    let (art, _, color) = p.tile_def(ch);
    let mut g = G::new(s);
    g.cell(x, y, size);
    let hv = hash(x.div_euclid(size.max(1)), y.div_euclid(size.max(1)), ch as u32);
    let f = if p.tile_flags(ch).1 { frame } else { 0 };
    draw_art(&mut g, art, base_color(art, color), hv, f, Ctx::default());
}

/// Tile alte, che proiettano ombra sul pavimento sotto.
const TALL: &[&str] = &["muro", "casa", "scaffale", "porta"];

/// Disegna la parte visibile del terreno della mappa con l'angolo in (ox, oy) e tile di lato
/// `ts`. Rifiniture: autotile (rive curve, sentieri morbidi, muri e tetti continui), tile animate,
/// ombra sotto muri e mobili alti, porte sullo sfondo del muro accanto, ponti orientati.
/// Il livello sopra si disegna a parte con `map_over`, dopo i personaggi.
pub fn map_tiles<S: Surface + ?Sized>(s: &mut S, p: &Project, map: &Map, ox: i32, oy: i32, ts: i32, frame: u32) {
    map_layer(s, p, map, ox, oy, ts, frame, [0, 0, i32::MAX, i32::MAX], false, 255);
}

// ---------------------------------------------------------------- personaggi

const S_CAPE: u16 = 1;
const S_LONG: u16 = 2;
const S_HAT: u16 = 4;
const S_CROWN: u16 = 8;
const S_HELM: u16 = 16;
const S_CAP: u16 = 32;
const S_STRAW: u16 = 64;
const S_BEARD: u16 = 128;
const S_HOOD: u16 = 256;
const S_EARS: u16 = 512;
const S_SKULL: u16 = 1024;
const S_SMALL: u16 = 2048;
const S_MASK: u16 = 4096;
const S_SACK: u16 = 8192;

/// Accessori dei preset umani (gli aspetti del progetto ereditano quelli della base).
const STYLES: &[(&str, u16)] = &[
    ("eroe", S_CAPE),
    ("eroina", S_LONG),
    ("mago", S_HAT | S_BEARD),
    ("ladro", S_MASK),
    ("chierico", S_HOOD),
    ("guardia", S_HELM),
    ("vecchio", S_BEARD),
    ("bambino", S_SMALL),
    ("mercante", S_SACK),
    ("re", S_CROWN | S_CAPE),
    ("contadino", S_STRAW),
    ("marinaio", S_CAP),
    ("goblin", S_EARS | S_SMALL),
    ("scheletro", S_SKULL),
];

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

/// Accessori dell'aspetto `look` (attraverso la base del progetto).
fn style(p: &Project, look: &str) -> u16 {
    let base = crate::model::get(&p.looks, look).map_or(look, |l| l.base.as_str());
    STYLES.iter().find(|s| s.0 == base).map_or(0, |s| s.1)
}

/// Disegna il personaggio con aspetto `look` (preset o aspetto del progetto) centrato in basso
/// su (cx, base), alto circa `size` px, rivolto verso `dir`; `step` alterna il passo.
pub fn figure<S: Surface + ?Sized>(s: &mut S, p: &Project, look: &str, dir: Dir, step: bool, cx: i32, base: i32, size: i32) {
    if crate::mascots::figure(s, p, look, dir, step, cx, base, size) {
        return;
    }
    let mut g = G::new(s);
    pose(&mut g, p, look, dir, step, if step { PI / 2.0 } else { 0.0 }, cx as f32, base as f32, size as f32);
}

/// Mostro (o personaggio) grande per la battaglia, con animazione d'attesa (`frame`):
/// respiro, saltelli, ali che battono, fluttuare. Guarda a destra (verso il gruppo).
pub fn monster<S: Surface + ?Sized>(s: &mut S, p: &Project, look: &str, cx: i32, base: i32, size: i32, frame: u32) {
    if crate::mascots::monster(s, p, look, cx, base, size, frame) {
        return;
    }
    let mut g = G::new(s);
    pose(&mut g, p, look, Dir::Down, false, frame as f32 * 0.12, cx as f32, base as f32, size as f32);
}

fn pose<S: Surface + ?Sized>(g: &mut G<S>, p: &Project, look: &str, dir: Dir, step: bool, t: f32, cx: f32, base: f32, size: f32) {
    let (shape, c) = resolve_look(p, look);
    let st = style(p, look);
    let k = size / 32.0 * if st & S_SMALL != 0 { 0.84 } else { 1.0 };
    g.at(cx, base, k);
    if dir == Dir::Left {
        g.ax = -k;
    }
    body(g, shape, c, st, dir, step, t);
}

/// Corpo per forma, nello spazio di 32 unità con i piedi in (0, 0).
fn body<S: Surface + ?Sized>(g: &mut G<S>, shape: &str, c: [u32; 3], st: u16, dir: Dir, step: bool, t: f32) {
    match shape {
        "slime" => slime(g, c, dir, t),
        "volante" => bat(g, c, dir, t),
        "bestia" => beast(g, c, dir, step, t),
        "spettro" => ghost(g, c, dir, t),
        "drago" => dragon(g, c, dir, t),
        "golem" => golem(g, c, dir, step, t),
        "oggetto" => signpost(g, c),
        _ => human(g, c, st, dir, step, t),
    }
}

fn shadow<S: Surface + ?Sized>(g: &mut G<S>, rx: f32, a: u8) {
    g.e(0.0, -0.4, rx, rx * 0.28);
    g.go(0x000000, a);
}

fn human<S: Surface + ?Sized>(g: &mut G<S>, c: [u32; 3], st: u16, dir: Dir, step: bool, t: f32) {
    let (cl, skin) = (c[0], c[2]);
    let hair = if st & S_CAP != 0 { 0x4A3020 } else { c[1] };
    let side = matches!(dir, Dir::Left | Dir::Right);
    let back = dir == Dir::Up;
    let front = dir == Dir::Down;
    let pants = mix(cl, 0x2A2838, 160);
    let skull = st & S_SKULL != 0;
    let b = sin(t) * 0.3; // respiro
    let sw = if step { 1.0 } else { 0.0 };
    shadow(g, 7.2, 60);

    // Dietro al corpo: mantello, capelli lunghi, sacco.
    if st & S_CAPE != 0 && !back {
        g.pg(&[(-5.5, -18.5 + b), (5.5, -18.5 + b), (7.8, -5.0), (-7.8, -5.0)]);
        g.go(dk(CAPE, 30), 255);
    }
    if st & S_LONG != 0 && !back {
        let x = if side { -9.0 } else { -8.4 };
        g.r(x, -27.0, if side { 12.0 } else { 16.8 }, 15.5, 5.0);
        g.go(dk(hair, 25), 255);
    }
    if st & S_SACK != 0 && side {
        g.e(-6.0, -13.0, 4.2, 5.2);
        g.go(0xB08A5A, 255);
    }

    // Gambe e scarpe.
    if side {
        let a = 0.6 + 2.2 * sw;
        g.sg(0.0, -8.5, -a, -1.6, 3.1);
        g.go(dk(pants, 50), 255);
        g.e(-a + 0.7, -1.1, 2.0, 1.2);
        g.go(0x2E2420, 255);
        g.sg(0.0, -8.5, a, -1.6 - sw * 0.6, 3.1);
        g.go(pants, 255);
        g.e(a + 0.7, -1.1 - sw * 0.6, 2.0, 1.2);
        g.go(0x3A2E28, 255);
    } else {
        let (l, r) = (sw * 1.3, 0.0);
        g.r(-4.1, -9.0, 3.4, 8.2 - l, 1.5);
        g.r(0.7, -9.0, 3.4, 8.2 - r, 1.5);
        g.go(pants, 255);
        g.e(-2.4, -1.2 - l, 2.0, 1.2);
        g.e(2.4, -1.2 - r, 2.0, 1.2);
        g.go(0x3A2E28, 255);
    }

    // Busto e braccia.
    let arm = dk(cl, 35);
    if side {
        g.r(-4.6, -18.5 + b, 9.2, 10.6, 3.4);
        g.go(cl, 255);
        g.r(-3.8, -17.5 + b, 3.0, 7.0, 1.5);
        g.go(lt(cl, 45), 80);
        g.r(-4.0, -10.6, 8.0, 1.4, 0.6);
        g.go(dk(cl, 70), 255);
        g.r(-1.4 + sw * 1.6, -17.6 + b, 2.8, 7.8, 1.4);
        g.go(arm, 255);
        g.e(0.0 + sw * 1.6, -9.6 + b, 1.5, 1.5);
        g.go(skin, 255);
    } else {
        let (la, ra) = (sw * 0.9, -sw * 0.9);
        g.r(-8.1, -17.4 + la + b, 2.8, 7.8, 1.4);
        g.r(5.3, -17.4 + ra + b, 2.8, 7.8, 1.4);
        g.go(arm, 255);
        g.e(-6.7, -9.4 + la + b, 1.5, 1.5);
        g.e(6.7, -9.4 + ra + b, 1.5, 1.5);
        g.go(skin, 255);
        g.r(-6.0, -18.5 + b, 12.0, 10.6, 3.6);
        g.go(cl, 255);
        g.r(-5.0, -17.6 + b, 3.6, 7.0, 1.7);
        g.go(lt(cl, 45), 80);
        g.r(-5.2, -10.8, 10.4, 1.5, 0.6);
        g.go(dk(cl, 70), 255);
        if front && !skull {
            g.r(-0.6, -10.7, 1.2, 1.3, 0.3);
            g.go(GOLD, 255);
        }
    }
    if skull {
        for y in [-16.0, -14.0, -12.2] {
            g.r(if side { -3.0 } else { -4.0 }, y + b, if side { 6.0 } else { 8.0 }, 0.7, 0.35);
        }
        g.go(dk(cl, 110), 220);
    }
    if back {
        if st & S_CAPE != 0 {
            g.pg(&[(-6.2, -18.5 + b), (6.2, -18.5 + b), (7.8, -5.0), (-7.8, -5.0)]);
            g.go(CAPE, 255);
            g.pg(&[(-6.2, -18.5 + b), (6.2, -18.5 + b), (6.4, -17.0 + b), (-6.4, -17.0 + b)]);
            g.go(lt(CAPE, 50), 200);
        }
        if st & S_SACK != 0 {
            g.e(0.0, -13.0, 5.6, 5.4);
            g.go(0xB08A5A, 255);
            g.sg(-2.0, -17.0, 2.0, -17.0, 1.0);
            g.go(dk(0xB08A5A, 60), 255);
        }
    } else if st & S_SACK != 0 && front {
        g.sg(-5.0, -18.0 + b, 4.6, -10.5, 1.1);
        g.go(0x7A5A3A, 255);
    }

    // Testa.
    let hy = -23.5 + b;
    if st & S_HOOD != 0 {
        g.e(0.0, hy - 0.5, 9.8, 9.2);
        g.go(dk(cl, 30), 255);
    }
    if st & S_LONG != 0 && back {
        g.r(-8.4, hy - 3.5, 16.8, 15.5, 5.0);
        g.go(hair, 255);
    }
    g.e(0.0, hy, 8.2, 7.6);
    g.go(skin, 255);
    if st & S_EARS != 0 && !back {
        if side {
            g.pg(&[(-1.0, hy - 0.5), (-6.0, hy - 5.0), (-2.0, hy + 2.5)]);
        } else {
            g.pg(&[(-7.6, hy), (-12.5, hy - 3.5), (-7.4, hy + 2.6)]);
            g.pg(&[(7.6, hy), (12.5, hy - 3.5), (7.4, hy + 2.6)]);
        }
        g.go(dk(skin, 20), 255);
    }

    // Capelli.
    if !skull {
        if back {
            g.e(0.0, hy - 0.5, 8.7, 8.0);
            g.r(-8.3, hy - 1.0, 16.6, 6.0, 2.8);
            g.go(hair, 255);
            g.e(-2.0, hy - 5.2, 4.0, 1.4);
            g.go(lt(hair, 60), 140);
        } else if side {
            g.e(-1.4, hy - 2.4, 8.0, 6.2);
            g.r(-8.6, hy - 2.4, 6.0, 8.0, 2.4);
            g.e(3.4, hy - 4.6, 5.2, 2.6);
            g.go(hair, 255);
            g.e(-0.5, hy - 6.2, 3.6, 1.2);
            g.go(lt(hair, 60), 140);
        } else {
            g.e(0.0, hy - 2.9, 8.7, 5.6);
            g.pg(&[
                (-8.7, hy - 2.5),
                (-8.4, hy + 2.5),
                (-6.6, hy - 0.2),
                (-4.6, hy + 1.0),
                (-2.8, hy - 0.8),
                (0.0, hy + 0.6),
                (2.6, hy - 0.8),
                (4.6, hy + 1.0),
                (6.6, hy - 0.2),
                (8.4, hy + 2.5),
                (8.7, hy - 2.5),
            ]);
            g.go(hair, 255);
            g.e(-2.6, hy - 5.4, 3.2, 1.2);
            g.go(lt(hair, 60), 140);
        }
    }

    // Viso.
    if front {
        if skull {
            g.e(-3.0, hy + 1.6, 2.0, 2.2);
            g.e(3.0, hy + 1.6, 2.0, 2.2);
            g.pg(&[(0.0, hy + 3.6), (-0.8, hy + 5.0), (0.8, hy + 5.0)]);
            g.go(INK, 255);
            g.r(-2.4, hy + 5.8, 4.8, 0.5, 0.2);
            g.go(dk(skin, 90), 255);
        } else {
            g.e(-3.0, hy + 2.3, 1.15, 1.65);
            g.e(3.0, hy + 2.3, 1.15, 1.65);
            g.go(INK, 255);
            g.e(-2.6, hy + 1.7, 0.5, 0.5);
            g.e(3.4, hy + 1.7, 0.5, 0.5);
            g.go(WHITE, 255);
            g.e(-5.3, hy + 4.2, 1.3, 0.7);
            g.e(5.3, hy + 4.2, 1.3, 0.7);
            g.go(0xFF8A80, 80);
            g.sg(-0.7, hy + 5.3, 0.7, hy + 5.3, 0.55);
            g.go(dk(skin, 90), 255);
        }
    } else if side {
        if skull {
            g.e(4.2, hy + 1.8, 1.6, 2.0);
            g.go(INK, 255);
        } else {
            g.e(4.4, hy + 2.2, 0.95, 1.6);
            g.go(INK, 255);
            g.e(4.7, hy + 1.6, 0.4, 0.4);
            g.go(WHITE, 255);
            g.e(4.6, hy + 4.4, 1.2, 0.7);
            g.go(0xFF8A80, 80);
            g.e(-2.4, hy + 1.8, 1.1, 1.5);
            g.go(dk(skin, 30), 255);
            g.e(7.9, hy + 3.2, 0.9, 0.8);
            g.go(skin, 255);
        }
    }

    // Accessori sopra la testa.
    if st & S_BEARD != 0 && !back {
        let bc = lt(hair, 30);
        if side {
            g.pg(&[(1.0, hy + 3.5), (7.8, hy + 3.0), (5.5, hy + 9.5), (2.0, hy + 7.0)]);
        } else {
            g.pg(&[(-6.6, hy + 2.6), (-5.0, hy + 8.4), (0.0, hy + 11.4), (5.0, hy + 8.4), (6.6, hy + 2.6), (3.0, hy + 4.4), (0.0, hy + 3.9), (-3.0, hy + 4.4)]);
        }
        g.go(bc, 255);
    }
    if st & S_MASK != 0 && !back {
        if side {
            g.r(-1.0, hy + 3.3, 9.2, 4.2, 1.8);
        } else {
            g.r(-7.6, hy + 3.2, 15.2, 4.4, 2.0);
        }
        g.go(dk(cl, 25), 255);
    }
    if st & S_MASK != 0 {
        g.e(0.0, hy - 4.2, 8.9, 4.0);
        g.go(0x8E2B2B, 255);
        let kx = if side {
            -8.0
        } else if back {
            0.0
        } else {
            8.0
        };
        if !front {
            g.pg(&[(kx, hy - 3.0), (kx - 3.0, hy + 1.5), (kx - 0.5, hy + 1.0), (kx + 1.0, hy + 2.5)]);
            g.go(0x8E2B2B, 255);
        }
    }
    if st & S_HOOD != 0 {
        g.e(0.0, hy - 4.2, 9.4, 5.4);
        if back {
            g.e(0.0, hy, 9.6, 9.0);
        }
        g.go(cl, 255);
        if !back {
            g.r(-7.0, hy - 1.2, 14.0, 0.9, 0.45);
            g.go(GOLD, 255);
        }
    }
    if st & S_HAT != 0 {
        g.e(0.0, hy - 4.6, 10.8, 2.4);
        g.go(dk(cl, 40), 255);
        g.pg(&[(-6.2, hy - 5.0), (-1.0, hy - 14.0), (3.8, hy - 18.5), (2.8, hy - 14.5), (6.2, hy - 5.0)]);
        g.go(cl, 255);
        g.r(-5.9, hy - 7.0, 11.8, 1.6, 0.6);
        g.go(GOLD, 255);
        g.pg(&[(-6.2, hy - 5.0), (-1.0, hy - 14.0), (-0.2, hy - 13.4), (-4.4, hy - 5.2)]);
        g.go(lt(cl, 40), 150);
    }
    if st & S_CROWN != 0 {
        g.pg(&[(-5.2, hy - 4.4), (-5.8, hy - 10.2), (-3.0, hy - 7.6), (0.0, hy - 11.2), (3.0, hy - 7.6), (5.8, hy - 10.2), (5.2, hy - 4.4)]);
        g.go(0xFFD54A, 255);
        g.r(-5.2, hy - 5.8, 10.4, 1.4, 0.4);
        g.go(0xD9A520, 255);
        g.e(0.0, hy - 7.2, 0.9, 0.9);
        g.go(0xE03A4A, 255);
    }
    if st & S_HELM != 0 {
        g.e(0.0, hy - 3.0, 9.0, 6.4);
        g.go(STEEL, 255);
        g.r(-9.2, hy - 1.6, 18.4, 2.0, 1.0);
        g.go(dk(STEEL, 50), 255);
        g.r(-0.8, hy - 10.0, 1.6, 6.0, 0.8);
        g.go(lt(STEEL, 60), 255);
        g.e(-3.0, hy - 5.8, 2.6, 1.2);
        g.go(WHITE, 110);
    }
    if st & S_CAP != 0 {
        g.e(0.0, hy - 4.8, 7.8, 3.4);
        g.go(c[1], 255);
        g.r(-7.8, hy - 4.2, 15.6, 1.7, 0.8);
        g.go(cl, 255);
    }
    if st & S_STRAW != 0 {
        g.e(0.0, hy - 3.6, 12.2, 3.0);
        g.go(0xE8C870, 255);
        g.e(0.0, hy - 5.8, 6.6, 3.8);
        g.go(0xD9B65A, 255);
        g.r(-6.4, hy - 5.0, 12.8, 1.3, 0.6);
        g.go(0xB5452F, 255);
    }
}

fn slime<S: Surface + ?Sized>(g: &mut G<S>, c: [u32; 3], dir: Dir, t: f32) {
    shadow(g, 10.0, 60);
    let sq = sin(t) * 0.08;
    let (ax, ay) = (g.ax, g.ay);
    g.ax = ax * (1.0 + sq);
    g.ay = ay * (1.0 - sq);
    g.mv(-11.0, -1.2);
    g.cu(-12.5, -9.0, -6.0, -16.0, -0.8, -17.2);
    g.qu(0.6, -19.8, 1.8, -17.0);
    g.cu(7.0, -15.5, 12.5, -9.0, 11.0, -1.2);
    g.qu(0.0, 0.6, -11.0, -1.2);
    g.cl();
    g.go(c[0], 255);
    g.e(0.0, -3.4, 9.0, 2.4);
    g.go(dk(c[0], 50), 110);
    g.e(-4.6, -12.0, 3.4, 2.2);
    g.go(WHITE, 120);
    g.e(-7.0, -8.6, 1.0, 1.3);
    g.go(WHITE, 150);
    if dir != Dir::Up {
        let (e0, e1, dx) = match dir {
            Dir::Left | Dir::Right => (2.6, 7.0, 0.5),
            _ => (-3.6, 3.6, 0.0),
        };
        for x in [e0, e1] {
            g.e(x, -8.4, 2.0, 2.6);
        }
        g.go(c[2], 255);
        for x in [e0, e1] {
            g.e(x + dx, -8.0, 1.2, 1.7);
        }
        g.go(INK, 255);
        for x in [e0, e1] {
            g.e(x + dx + 0.4, -8.7, 0.45, 0.45);
        }
        g.go(WHITE, 255);
        let m = (e0 + e1) / 2.0;
        g.pl(&[(m - 1.4, -4.9), (m, -4.1), (m + 1.4, -4.9)], 0.6);
        g.go(c[1], 255);
    }
    g.ax = ax;
    g.ay = ay;
}

fn bat<S: Surface + ?Sized>(g: &mut G<S>, c: [u32; 3], dir: Dir, t: f32) {
    shadow(g, 5.0, 40);
    let y = -15.0 + sin(t) * 1.5;
    let f = cos(t * 2.0) * 4.0;
    for s in [-1.0f32, 1.0] {
        let w = |x: f32, yy: f32| (x * s, yy);
        g.pg(&[
            w(2.5, y - 1.0),
            w(8.0, y - 6.0 + f),
            w(15.0, y - 4.0 + f),
            w(13.0, y + 1.0 + f * 0.5),
            w(10.5, y - 0.2 + f * 0.5),
            w(8.0, y + 3.0 + f * 0.3),
            w(5.6, y + 1.8),
            w(2.5, y + 3.5),
        ]);
    }
    g.go(c[1], 255);
    for s in [-1.0f32, 1.0] {
        g.pl(&[(2.5 * s, y - 1.0), (8.0 * s, y - 6.0 + f), (15.0 * s, y - 4.0 + f)], 0.7);
        g.sg(8.0 * s, y - 6.0 + f, 10.5 * s, y - 0.2 + f * 0.5, 0.5);
    }
    g.go(c[0], 255);
    g.pg(&[(-3.4, y - 3.0), (-2.6, y - 8.0), (-0.8, y - 4.4)]);
    g.pg(&[(3.4, y - 3.0), (2.6, y - 8.0), (0.8, y - 4.4)]);
    g.e(0.0, y, 4.6, 5.0);
    g.go(c[0], 255);
    g.e(-1.4, y - 2.2, 2.0, 1.4);
    g.go(lt(c[0], 50), 120);
    if dir != Dir::Up {
        let dx = if matches!(dir, Dir::Left | Dir::Right) { 1.6 } else { 0.0 };
        g.e(-1.8 + dx, y - 0.6, 1.3, 1.1);
        g.e(1.8 + dx, y - 0.6, 1.3, 1.1);
        g.go(c[2], 255);
        g.e(-1.5 + dx, y - 0.9, 0.4, 0.4);
        g.e(2.1 + dx, y - 0.9, 0.4, 0.4);
        g.go(WHITE, 255);
        g.pg(&[(-1.0 + dx, y + 2.0), (-0.4 + dx, y + 3.4), (0.0 + dx, y + 2.0)]);
        g.pg(&[(0.4 + dx, y + 2.0), (1.0 + dx, y + 3.4), (1.4 + dx, y + 2.0)]);
        g.go(WHITE, 255);
    }
}

fn ghost<S: Surface + ?Sized>(g: &mut G<S>, c: [u32; 3], dir: Dir, t: f32) {
    shadow(g, 6.0, 35);
    let y = sin(t) * 1.5 - 3.0;
    let w = sin(t * 2.0) * 0.8;
    g.mv(-8.0, -22.0 + y);
    g.cu(-8.0, -33.0 + y, 8.0, -33.0 + y, 8.0, -22.0 + y);
    g.ln(8.0, -6.0 + y);
    g.qu(6.0, -2.0 + y + w, 4.0, -6.0 + y);
    g.qu(2.0, -2.0 + y - w, 0.0, -6.0 + y);
    g.qu(-2.0, -2.0 + y + w, -4.0, -6.0 + y);
    g.qu(-6.0, -2.0 + y - w, -8.0, -6.0 + y);
    g.cl();
    g.e(-9.0, -15.0 + y - w, 2.4, 1.6);
    g.e(9.0, -15.0 + y + w, 2.4, 1.6);
    g.go(c[0], 220);
    g.e(4.0, -15.0 + y, 3.0, 7.0);
    g.go(c[1], 90);
    g.e(-3.5, -25.0 + y, 2.6, 1.6);
    g.go(WHITE, 120);
    if dir != Dir::Up {
        let dx = if matches!(dir, Dir::Left | Dir::Right) { 2.4 } else { 0.0 };
        g.e(-3.0 + dx, -21.0 + y, 1.4, 2.2);
        g.e(3.0 + dx, -21.0 + y, 1.4, 2.2);
        g.e(dx, -15.8 + y, 1.3, 1.8 + w * 0.3);
        g.go(c[2], 255);
    }
}

fn beast<S: Surface + ?Sized>(g: &mut G<S>, c: [u32; 3], dir: Dir, step: bool, t: f32) {
    if dir == Dir::Up {
        g.ax = -g.ax;
    }
    shadow(g, 11.0, 60);
    let s = if step { 1.6 } else { 0.0 };
    let b = 1.6 + sin(t) * 0.3;
    let tw = sin(t * 1.5) * 0.8;
    g.pl(&[(-7.5, -11.0 + b), (-11.5, -14.0 + b), (-13.0 + tw, -18.0 + b)], 2.6);
    g.go(c[0], 255);
    g.e(-13.0 + tw, -18.6 + b, 1.6, 1.8);
    g.go(c[1], 255);
    g.sg(-5.5, -6.5, -5.5 + s, -1.4, 2.4);
    g.sg(5.5, -6.5, 5.5 - s, -1.4, 2.4);
    g.go(dk(c[0], 60), 255);
    g.e(0.0, -10.5 + b, 9.0, 5.0);
    g.go(c[0], 255);
    g.e(0.5, -7.7 + b, 6.5, 2.2);
    g.go(c[1], 200);
    g.e(-1.0, -13.6 + b, 6.0, 1.4);
    g.go(lt(c[0], 45), 110);
    g.sg(-7.0, -6.5, -7.0 - s, -1.4, 2.8);
    g.sg(4.0, -6.5, 4.0 + s, -1.4, 2.8);
    g.go(c[0], 255);
    g.e(-6.6 - s, -1.2, 1.8, 1.0);
    g.e(4.4 + s, -1.2, 1.8, 1.0);
    g.go(dk(c[0], 40), 255);
    let hy = -15.0 + b;
    g.pg(&[(5.8, hy - 2.6), (6.6, hy - 8.0), (9.2, hy - 3.6)]);
    g.pg(&[(8.8, hy - 3.8), (10.6, hy - 8.2), (11.6, hy - 2.8)]);
    g.e(8.6, hy, 4.6, 4.2);
    g.go(c[0], 255);
    g.pg(&[(6.4, hy - 3.2), (6.8, hy - 6.4), (8.4, hy - 3.6)]);
    g.go(c[1], 200);
    g.e(12.0, hy + 1.6, 3.4, 2.3);
    g.go(lt(c[0], 30), 255);
    g.e(15.0, hy + 0.8, 0.95, 0.8);
    g.go(INK, 255);
    g.e(10.6, hy - 1.0, 1.15, 1.35);
    g.go(c[2], 255);
    g.e(10.9, hy - 1.0, 0.5, 1.1);
    g.go(INK, 255);
    g.pl(&[(12.0, hy + 3.2), (13.4, hy + 3.4), (14.6, hy + 2.8)], 0.45);
    g.go(dk(c[0], 80), 255);
}

fn dragon<S: Surface + ?Sized>(g: &mut G<S>, c: [u32; 3], dir: Dir, t: f32) {
    if dir == Dir::Up {
        g.ax = -g.ax;
    }
    shadow(g, 15.0, 70);
    let b = sin(t) * 0.5;
    let fl = sin(t * 1.4) * 2.5;
    let wing = |g: &mut G<S>, dx: f32, f: f32| {
        g.pg(&[
            (dx, -17.0 + b),
            (dx - 3.0, -32.0 + f),
            (dx - 9.0, -35.0 + f),
            (dx - 17.0, -30.0 + f),
            (dx - 12.5, -25.0 + f * 0.5),
            (dx - 9.5, -22.0),
            (dx - 5.0, -18.5 + b),
        ]);
    };
    wing(g, 3.0, fl * 0.7);
    g.go(dk(c[0], 90), 255);
    g.sg(-6.0, -9.0, -13.0, -7.0, 5.0);
    g.sg(-13.0, -7.0, -18.0, -10.0, 3.6);
    g.sg(-18.0, -10.0, -21.0, -15.0, 2.2);
    g.pg(&[(-21.8, -18.2), (-19.2, -14.0), (-23.6, -13.4)]);
    g.go(c[0], 255);
    g.sg(-4.0, -8.0, -5.5, -1.5, 3.6);
    g.sg(5.0, -8.0, 6.5, -1.5, 3.6);
    g.go(dk(c[0], 55), 255);
    for i in 0..5 {
        let x = -9.0 + i as f32 * 3.2;
        let y = -16.5 - (i as f32 * 0.5) + b;
        g.pg(&[(x - 1.2, y + 1.2), (x, y - 2.0), (x + 1.2, y + 1.2)]);
    }
    g.go(c[1], 255);
    g.e(-1.0, -11.0 + b, 9.6, 6.6);
    g.sg(4.0, -12.0 + b, 9.0, -23.0 + b, 6.0);
    g.go(c[0], 255);
    g.e(-0.5, -7.6 + b, 7.2, 2.8);
    g.sg(6.0, -11.0 + b, 9.5, -20.0 + b, 2.6);
    g.go(c[1], 255);
    for i in 0..4 {
        let x = -5.0 + i as f32 * 3.0;
        g.r(x, -9.0 + b, 0.4, 2.6, 0.2);
    }
    g.go(dk(c[1], 70), 160);
    g.e(-3.0, -14.5 + b, 5.0, 1.8);
    g.go(lt(c[0], 45), 100);
    let hy = -25.0 + b;
    g.pg(&[(7.8, hy - 2.4), (4.6, hy - 8.4), (9.6, hy - 3.4)]);
    g.pg(&[(10.0, hy - 3.0), (9.4, hy - 8.6), (12.2, hy - 3.2)]);
    g.go(c[1], 255);
    g.e(10.5, hy, 4.6, 3.9);
    g.r(11.0, hy - 1.4, 8.2, 4.4, 2.0);
    g.go(c[0], 255);
    g.r(12.0, hy + 1.6, 6.6, 1.6, 0.8);
    g.go(dk(c[0], 50), 255);
    g.pg(&[(13.0, hy + 1.8), (13.6, hy + 3.4), (14.2, hy + 1.8)]);
    g.pg(&[(16.0, hy + 1.8), (16.6, hy + 3.4), (17.2, hy + 1.8)]);
    g.go(WHITE, 255);
    g.e(17.8, hy - 0.4, 0.6, 0.5);
    g.go(INK, 255);
    g.e(11.6, hy - 1.2, 1.4, 1.2);
    g.go(c[2], 255);
    g.e(11.8, hy - 1.2, 0.4, 1.0);
    g.go(INK, 255);
    g.sg(-6.0, -8.0, -6.8, -1.5, 3.8);
    g.sg(3.0, -8.0, 3.6, -1.5, 3.8);
    g.go(c[0], 255);
    for x in [-8.4, -6.8, -5.2, 1.8, 3.4, 5.0] {
        g.e(x, -0.9, 0.7, 0.6);
    }
    g.go(WHITE, 220);
    wing(g, 1.0, fl);
    g.go(dk(c[0], 30), 255);
    g.pl(&[(1.0, -17.0 + b), (-2.0, -32.0 + fl), (-8.0, -35.0 + fl)], 0.8);
    g.sg(-2.0, -32.0 + fl, -8.5, -22.0, 0.5);
    g.sg(-8.0, -35.0 + fl, -11.5, -25.0 + fl * 0.5, 0.5);
    g.go(c[1], 200);
}

fn golem<S: Surface + ?Sized>(g: &mut G<S>, c: [u32; 3], dir: Dir, step: bool, t: f32) {
    shadow(g, 13.0, 70);
    let b = sin(t) * 0.5;
    let l = if step { 1.4 } else { 0.0 };
    g.r(-8.0, -11.0, 6.4, 11.0 - l, 2.2);
    g.r(1.6, -11.0, 6.4, 11.0, 2.2);
    g.go(dk(c[0], 40), 255);
    g.r(-16.5, -26.0 + b, 6.8, 17.0, 3.0);
    g.r(9.7, -26.0 + b, 6.8, 17.0, 3.0);
    g.go(dk(c[0], 20), 255);
    g.e(-13.1, -8.6 + b, 4.4, 3.6);
    g.e(13.1, -8.6 + b, 4.4, 3.6);
    g.go(dk(c[0], 35), 255);
    g.r(-10.5, -28.0 + b, 21.0, 18.5, 5.0);
    g.go(c[0], 255);
    g.r(-9.0, -26.6 + b, 18.0, 5.0, 2.5);
    g.go(lt(c[0], 35), 120);
    g.e(-11.6, -26.0 + b, 4.4, 3.2);
    g.e(11.6, -26.0 + b, 4.4, 3.2);
    g.go(lt(c[0], 15), 255);
    g.pl(&[(-7.0, -24.0 + b), (-5.0, -21.0 + b), (-6.2, -17.6 + b)], 0.7);
    g.pl(&[(6.5, -15.0 + b), (4.5, -13.0 + b), (5.4, -11.0 + b)], 0.7);
    g.go(c[1], 255);
    let back = dir == Dir::Up;
    if !back {
        g.e(0.0, -19.0 + b, 5.2, 5.2);
        g.go(c[2], 60);
        g.pg(&[(0.0, -22.2 + b), (2.4, -19.0 + b), (0.0, -15.8 + b), (-2.4, -19.0 + b)]);
        g.go(c[2], 255);
    }
    g.r(-5.4, -35.0 + b, 10.8, 8.4, 2.6);
    g.go(lt(c[0], 10), 255);
    g.r(-4.6, -34.2 + b, 9.2, 2.0, 1.0);
    g.go(lt(c[0], 45), 120);
    if !back {
        let dx = if matches!(dir, Dir::Left | Dir::Right) { 1.4 } else { 0.0 };
        g.r(-3.6 + dx, -31.4 + b, 2.6, 1.5, 0.7);
        g.r(1.0 + dx, -31.4 + b, 2.6, 1.5, 0.7);
        g.go(c[2], 255);
    }
    g.e(-6.0, -12.0 + b, 2.0, 1.0);
    g.e(7.0, -27.6 + b, 1.6, 0.8);
    g.go(0x6FA04A, 200);
}

fn signpost<S: Surface + ?Sized>(g: &mut G<S>, c: [u32; 3]) {
    shadow(g, 6.0, 60);
    g.r(-1.2, -13.0, 2.4, 12.6, 1.0);
    g.go(c[1], 255);
    g.r(-9.0, -21.5, 18.0, 10.0, 2.0);
    g.go(dk(c[0], 40), 255);
    g.r(-9.0, -22.0, 18.0, 9.2, 2.0);
    g.go(c[0], 255);
    g.r(-8.2, -21.4, 16.4, 1.1, 0.5);
    g.go(lt(c[0], 60), 140);
    g.r(-6.0, -19.0, 12.0, 1.1, 0.5);
    g.r(-6.0, -16.4, 8.0, 1.1, 0.5);
    g.go(dk(c[0], 100), 220);
    g.e(-7.6, -17.4, 0.5, 0.5);
    g.e(7.6, -17.4, 0.5, 0.5);
    g.go(dk(c[0], 120), 255);
}

// ---------------------------------------------------------------- oggetti

/// Forziere nella cella (x, y) di lato `size`; aperto mostra il bagliore del tesoro.
pub fn chest<S: Surface + ?Sized>(s: &mut S, x: i32, y: i32, size: i32, open: bool) {
    let mut g = G::new(s);
    g.at(x as f32, y as f32, size as f32 / 16.0);
    let wood = 0x9B5A2B;
    let band = 0xE0B040;
    g.e(8.0, 14.4, 6.8, 1.6);
    g.go(0x000000, 70);
    g.r(2.0, 7.0, 12.0, 7.6, 1.2);
    g.go(wood, 255);
    g.r(2.0, 12.4, 12.0, 2.2, 1.0);
    g.go(dk(wood, 50), 255);
    if open {
        g.r(2.0, 1.4, 12.0, 4.2, 1.6);
        g.go(dk(wood, 60), 255);
        g.r(2.6, 6.2, 10.8, 2.4, 0.8);
        g.go(0x2A1608, 255);
        g.e(8.0, 5.0, 7.0, 4.0);
        g.go(0xFFE58A, 90);
        for (i, &(cx, cy)) in [(5.6, 7.0), (8.0, 6.4), (10.4, 7.0), (6.8, 6.0), (9.2, 6.0)].iter().enumerate() {
            g.e(cx, cy, 1.1, 0.8);
            if i == 4 {
                g.go(0xFFD54A, 255);
            }
        }
        g.r(2.0, 1.4, 12.0, 1.0, 0.5);
        g.go(band, 255);
    } else {
        g.mv(2.0, 8.0);
        g.ln(2.0, 5.8);
        g.cu(2.0, 3.2, 4.0, 2.6, 8.0, 2.6);
        g.cu(12.0, 2.6, 14.0, 3.2, 14.0, 5.8);
        g.ln(14.0, 8.0);
        g.cl();
        g.go(lt(wood, 20), 255);
        g.r(3.0, 3.4, 10.0, 1.0, 0.5);
        g.go(lt(wood, 70), 120);
        g.r(2.0, 7.4, 12.0, 0.8, 0.3);
        g.go(dk(wood, 70), 200);
    }
    g.r(3.8, if open { 7.0 } else { 3.0 }, 1.4, if open { 7.6 } else { 11.6 }, 0.4);
    g.r(10.8, if open { 7.0 } else { 3.0 }, 1.4, if open { 7.6 } else { 11.6 }, 0.4);
    g.go(band, 255);
    if !open {
        g.r(7.0, 6.6, 2.0, 2.6, 0.5);
        g.go(band, 255);
        g.e(8.0, 7.9, 0.35, 0.5);
        g.go(INK, 255);
    }
}

/// Cartello di legno nella cella (x, y) di lato `size`.
pub fn sign<S: Surface + ?Sized>(s: &mut S, x: i32, y: i32, size: i32) {
    let mut g = G::new(s);
    g.at(x as f32 + size as f32 / 2.0, (y + size) as f32 - size as f32 * 0.06, size as f32 / 24.0);
    signpost(&mut g, [0x9B6B3D, 0x5A3D22, 0]);
}

/// Segnale di passaggio (porte, uscite): freccia che pulsa su un alone a terra.
pub fn door_marker<S: Surface + ?Sized>(s: &mut S, x: i32, y: i32, size: i32, frame: u32) {
    let mut g = G::new(s);
    g.at(x as f32, y as f32, size as f32 / 16.0);
    let ph = sin(frame as f32 * 0.15);
    g.e(8.0, 12.5, 5.5, 2.0);
    g.go(GOLD, (70.0 + 40.0 * ph) as u8);
    let dy = ph * 1.2;
    g.pg(&[(5.0, 4.0 + dy), (11.0, 4.0 + dy), (8.0, 8.5 + dy)]);
    g.go(INK, 120);
    g.pg(&[(5.4, 3.4 + dy), (10.6, 3.4 + dy), (8.0, 7.6 + dy)]);
    g.go(WHITE, 240);
}

// ---------------------------------------------------------------- interfaccia

/// Finestra di gioco: arrotondata, blu traslucido sfumato, bordo chiaro e ombra.
pub fn panel<S: Surface + ?Sized>(s: &mut S, x: i32, y: i32, w: i32, h: i32) {
    let r = 10.min(w / 4).min(h / 4).max(2);
    round_rect(s, x + 2, y + 4, w, h, r, 0x000000, 70);
    gradient_rect(s, x, y, w, h, r, PANEL, PANEL_DARK, 228);
    let (xf, yf, wf, hf, rf) = (x as f32, y as f32, w as f32, h as f32, r as f32);
    let mut p = Path::new();
    p.round_rect(xf + 3.0, yf + 3.0, wf - 6.0, hf * 0.45, (rf - 3.0).max(1.0), false);
    p.fill(s, WHITE, 14);
    ring(s, xf, yf, wf, hf, rf, 2.0, BORDER, 235);
    ring(s, xf + 2.0, yf + 2.0, wf - 4.0, hf - 4.0, (rf - 2.0).max(0.0), 1.0, 0x0A1030, 140);
}

/// Cursore: mano guantata che indica a destra, nel riquadro (x, y) di lato `size`.
pub fn cursor<S: Surface + ?Sized>(s: &mut S, x: i32, y: i32, size: i32) {
    let mut g = G::new(s);
    g.at(x as f32, y as f32, size as f32 / 16.0);
    // Pezzi del guanto: (x, y, w, h, raggio).
    const HAND: [(f32, f32, f32, f32, f32); 5] =
        [(1.0, 5.0, 8.0, 8.6, 3.0), (6.0, 4.6, 9.6, 3.2, 1.6), (6.4, 7.6, 4.6, 2.6, 1.3), (6.0, 10.0, 4.2, 2.6, 1.3), (2.6, 3.2, 4.6, 3.2, 1.6)];
    for &(a, b, w, h, r) in &HAND {
        g.r(a + 0.6, b + 1.0, w, h, r);
    }
    g.go(0x000000, 80);
    for &(a, b, w, h, r) in &HAND {
        g.r(a - 0.8, b - 0.8, w + 1.6, h + 1.6, r + 0.8);
    }
    g.go(INK, 255);
    for &(a, b, w, h, r) in &HAND {
        g.r(a, b, w, h, r);
    }
    g.go(WHITE, 255);
    g.pl(&[(6.5, 7.8), (10.4, 7.8)], 0.45);
    g.pl(&[(6.5, 10.2), (9.6, 10.2)], 0.45);
    g.go(0xB8C0D8, 255);
    g.r(1.8, 9.6, 6.0, 3.4, 1.7);
    g.go(0xD8DEEC, 255);
    g.r(1.0, 12.0, 4.0, 2.4, 0.8);
    g.go(GOLD, 255);
}

/// Barra (PV, PM, tempo attivo): binario scuro, riempimento `val/max` con riflesso, bordo.
pub fn bar<S: Surface + ?Sized>(s: &mut S, x: i32, y: i32, w: i32, h: i32, val: i32, max: i32, rgb: u32) {
    let r = h / 2;
    round_rect(s, x, y, w, h, r, 0x0A0F24, 220);
    let f = if max > 0 { (w as i64 * val.clamp(0, max) as i64 / max as i64) as i32 } else { 0 };
    if f > 0 {
        let mut p = Path::new();
        let (xf, yf, ff, hf) = (x as f32 + 1.0, y as f32 + 1.0, (f as f32 - 2.0).max(h as f32 - 2.0).min(w as f32 - 2.0), h as f32 - 2.0);
        p.round_rect(xf, yf, ff, hf, hf / 2.0, false);
        p.fill(s, rgb, 255);
        p.clear();
        p.round_rect(xf + 1.0, yf + 0.5, (ff - 2.0).max(1.0), hf * 0.45, hf * 0.22, false);
        p.fill(s, lt(rgb, 120), 150);
    }
    ring(s, x as f32, y as f32, w as f32, h as f32, r as f32, 1.0, BORDER, 120);
}

/// Busto per i dialoghi nel riquadro (x, y) di lato `size`: sfondo, testa grande, spalle.
pub fn portrait<S: Surface + ?Sized>(s: &mut S, p: &Project, look: &str, x: i32, y: i32, size: i32) {
    if crate::mascots::portrait(s, p, look, crate::mascots::Umore::Normale, x, y, size) {
        return;
    }
    let r = (size / 8).max(2);
    gradient_rect(s, x, y, size, size, r, 0x5A79C8, 0x1C2A5E, 255);
    let (shape, _) = resolve_look(p, look);
    {
        let mut g = G::new(s);
        g.set_clip(x + 2, y + 2, x + size - 2, y + size - 2);
        let sz = size as f32;
        g.e(x as f32 + sz * 0.5, y as f32 + sz * 0.4, sz * 0.42, sz * 0.36);
        g.go(WHITE, 26);
        let cx = x as f32 + sz / 2.0;
        if shape == "umano" {
            // Testa al 40% dell'altezza, larga circa metà del riquadro.
            let k = sz / 30.0;
            pose(&mut g, p, look, Dir::Down, false, 0.0, cx, y as f32 + sz * 0.42 + 23.5 * k, sz * 32.0 / 30.0);
        } else {
            pose(&mut g, p, look, Dir::Down, false, 0.0, cx, y as f32 + sz * 0.92, sz * 0.8);
        }
    }
    ring(s, x as f32, y as f32, size as f32, size as f32, r as f32, 2.0, BORDER, 235);
}

// ---------------------------------------------------------------- Mode 7

/// Telecamera del finto 3D. (x, y) è il punto guardato, in tile (il centro di una cella è
/// +0,5); `angle` in radianti (0 = nord, positivo = orario); `height` = quota dell'occhio in
/// tile (più alta = più lontana); `horizon` = riga dell'orizzonte in pixel (≤ 0 = 3/8 dello
/// schermo); `fov` = apertura orizzontale in radianti.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cam7 {
    pub x: f32,
    pub y: f32,
    pub angle: f32,
    pub height: f32,
    pub horizon: i32,
    pub fov: f32,
}

impl Cam7 {
    /// Segue il punto (x, y) guardando a nord, poco inclinata.
    pub fn follow(x: f32, y: f32) -> Cam7 {
        Cam7 { x, y, angle: 0.0, height: 3.0, horizon: 0, fov: 1.1 }
    }
}

/// Proiezione pronta per uno schermo w × h: occhio, assi avanti e destra, focale.
struct V7 {
    ex: f32,
    ey: f32,
    fx: f32,
    fy: f32,
    rx: f32,
    ry: f32,
    focal: f32,
    hz: i32,
    eh: f32,
    cx: f32,
}

/// Distanze della nebbia (tile): da NEAR inizia, a FAR è quasi piena.
const NEAR: f32 = 9.0;
const FAR: f32 = 60.0;
/// Oltre FAR resta una foschia leggera fino a HAZE, dove il suolo diventa cielo.
const HAZE: f32 = 1200.0;

/// Nebbia (0..=255) alla distanza `d`.
fn fog7(d: f32) -> u32 {
    let a = ((d - NEAR) / (FAR - NEAR)).clamp(0.0, 1.0);
    ((a * a * 0.5 + fsqrt((d / HAZE).min(1.0)) * 0.5) * 255.0) as u32
}

impl V7 {
    fn new(cam: &Cam7, w: i32, h: i32) -> V7 {
        let hz = if cam.horizon > 0 { cam.horizon } else { h * 3 / 8 };
        let half = (cam.fov * 0.5).clamp(0.1, 1.4);
        let focal = w as f32 * 0.5 * cos(half) / sin(half);
        // Il punto guardato cade all'80% dell'altezza: l'occhio sta indietro di `back`.
        let ty = (h as f32 * 0.8).max(hz as f32 + 8.0);
        let eh = cam.height.max(0.2);
        let back = eh * focal / (ty - hz as f32);
        let (fx, fy) = (sin(cam.angle), -cos(cam.angle));
        V7 { ex: cam.x - fx * back, ey: cam.y - fy * back, fx, fy, rx: -fy, ry: fx, focal, hz, eh, cx: w as f32 * 0.5 }
    }
    /// (x schermo, y del suolo, pixel per tile, distanza) del punto del mondo (wx, wy).
    fn project(&self, wx: f32, wy: f32) -> Option<(f32, f32, f32, f32)> {
        let (dx, dy) = (wx - self.ex, wy - self.ey);
        let d = dx * self.fx + dy * self.fy;
        if d < 0.3 {
            return None;
        }
        let u = dx * self.rx + dy * self.ry;
        let sc = self.focal / d;
        Some((self.cx + u * sc, self.hz as f32 + self.eh * sc, sc, d))
    }
}

/// Proietta il punto del mondo (wx, wy) in tile: x dello schermo, y del suolo e scala (pixel
/// per tile, da passare a `figure` come altezza). `None` se è dietro la telecamera.
pub fn project(cam: &Cam7, w: i32, h: i32, wx: f32, wy: f32) -> Option<(i32, i32, f32)> {
    V7::new(cam, w, h).project(wx, wy).map(|(x, y, s, _)| (x as i32, y as i32, s))
}

const SKY_TOP: u32 = 0x3F7FD8;
const SKY_LOW: u32 = 0xCDE6F7;

/// Tile disegnate in piedi in Mode 7 (sul suolo resta l'erba o la pietra).
fn billboard(art: &str) -> Option<&'static str> {
    match art {
        "albero" | "montagna" | "pozzo" | "casa" | "tetto" => Some("erba"),
        "muro" => Some("grotta"),
        "cristallo" => Some("grotta"),
        _ => None,
    }
}

/// Lato delle texture del suolo (potenza di 2) e livello ridotto.
const T7: usize = 32;
const T7S: usize = 8;

/// Finto 3D: cielo sfumato con nuvole e monti lontani sopra l'orizzonte, suolo in prospettiva
/// sotto. Ogni riga costa una divisione; ogni pixel una somma in virgola fissa e una lettura
/// della texture della tile (disegnata in vettoriale una volta per chiamata, con un livello
/// ridotto per il lontano) e nebbia verso l'orizzonte.
pub fn mode7<S: Surface + ?Sized>(s: &mut S, p: &Project, map: &Map, cam: &Cam7, frame: u32) {
    let (w, h) = (s.width(), s.height());
    if w <= 0 || h <= 0 {
        return;
    }
    let v = V7::new(cam, w, h);
    sky7(s, &v, cam, frame);

    // Texture delle tile presenti (più quella "di fuori" = l'angolo della mappa), una per
    // simbolo; le autotile vicine alla telecamera ne hanno una per combinazione di lati aperti
    // (`slot[ch * 16 + lati]`), così rive e sentieri si raccordano anche in prospettiva.
    let outside = map.tile(0, 0).unwrap_or(b'x');
    let mut slot = vec![u8::MAX; 256 * 16];
    let mut chars: Vec<(u8, auto::Nb)> = Vec::new();
    for &ch in core::iter::once(&outside).chain(map.tiles.iter()) {
        if slot[ch as usize * 16] == u8::MAX && chars.len() < 255 {
            slot[ch as usize * 16] = chars.len() as u8;
            chars.push((ch, auto::Nb::default()));
        }
    }
    let (mw, mh) = (map.w as i32, map.h as i32);
    let r = FAR as i32 + 2;
    let (wx0, wy0) = ((v.ex as i32 - r).clamp(0, mw), (v.ey as i32 - r).clamp(0, mh));
    let (wx1, wy1) = ((v.ex as i32 + r).clamp(wx0, mw), (v.ey as i32 + r).clamp(wy0, mh));
    let ww = (wx1 - wx0) as usize;
    let mut near = vec![0u8; ww * (wy1 - wy0) as usize];
    for ty in wy0..wy1 {
        for tx in wx0..wx1 {
            let ch = map.tiles[(ty * mw + tx) as usize] as usize;
            let mut k = slot[ch * 16];
            if let Some(n) = auto::ground_nb(p, map, tx, ty).filter(|n| n.open != 0) {
                let key = ch * 16 + n.open as usize;
                if slot[key] == u8::MAX && chars.len() < 255 {
                    slot[key] = chars.len() as u8;
                    chars.push((ch as u8, n));
                }
                if slot[key] != u8::MAX {
                    k = slot[key];
                }
            }
            near[(ty - wy0) as usize * ww + (tx - wx0) as usize] = k;
        }
    }
    const STRIDE: usize = T7 * T7 + T7S * T7S + 1;
    let mut tex = vec![0u32; chars.len() * STRIDE];
    {
        let mut buf = vec![0u32; T7 * T7];
        let mut px = Px { px: &mut buf, w: T7 as i32, h: T7 as i32 };
        let mut g = G::new(&mut px);
        for (i, (ch, n)) in chars.iter().enumerate() {
            let (art, _, col) = p.tile_def(*ch);
            let (art, c) = match billboard(art) {
                Some(a) => (a, base_color(a, 0)),
                None => (art, base_color(art, col)),
            };
            let f = if p.tile_flags(*ch).1 { frame } else { 0 };
            let hv = hash(*ch as i32, 1, 1);
            g.cell(0, 0, T7 as i32);
            draw_art(&mut g, art, c, hv, f, Ctx::default());
            auto::soft_edges(&mut g, art, c, n, hv, f);
            let t = &mut tex[i * STRIDE..(i + 1) * STRIDE];
            t[..T7 * T7].copy_from_slice(&g.s.px[..]);
            // Livello ridotto (media di blocchi 4×4) e colore medio.
            let k = T7 / T7S;
            let mut all = [0u32; 3];
            for by in 0..T7S {
                for bx in 0..T7S {
                    let mut acc = [0u32; 3];
                    for yy in 0..k {
                        for xx in 0..k {
                            let c = t[(by * k + yy) * T7 + bx * k + xx];
                            acc[0] += c >> 16;
                            acc[1] += (c >> 8) & 255;
                            acc[2] += c & 255;
                        }
                    }
                    let n = (k * k) as u32;
                    t[T7 * T7 + by * T7S + bx] = ((acc[0] / n) << 16) | ((acc[1] / n) << 8) | (acc[2] / n);
                    for j in 0..3 {
                        all[j] += acc[j];
                    }
                }
            }
            let n = (T7 * T7) as u32;
            t[STRIDE - 1] = ((all[0] / n) << 16) | ((all[1] / n) << 8) | (all[2] / n);
        }
    }

    for y in v.hz.max(0)..h {
        let dyr = (y - v.hz) as f32 + 0.5;
        let d = v.eh * v.focal / dyr;
        if d > HAZE {
            s.fill_rect(0, y, w, 1, SKY_LOW);
            continue;
        }
        let ft = fog7(d);
        let step = d / v.focal;
        let lx = v.ex + v.fx * d + v.rx * (0.5 - v.cx) * step;
        let ly = v.ey + v.fy * d + v.ry * (0.5 - v.cx) * step;
        let (mut fx, mut fy) = ((lx * 65536.0) as i32, (ly * 65536.0) as i32);
        let (dx, dy) = ((v.rx * step * 65536.0) as i32, (v.ry * step * 65536.0) as i32);
        let ppt = 1.0 / step;
        let level = if ppt >= 20.0 {
            0
        } else if ppt >= 5.0 {
            1
        } else {
            2
        };
        for x in 0..w {
            let (tx, ty) = (fx >> 16, fy >> 16);
            let (nx, ny) = ((tx - wx0) as u32 as usize, (ty - wy0) as u32 as usize);
            let k = if nx < ww && ty < wy1 && ty >= wy0 {
                near[ny * ww + nx]
            } else if tx >= 0 && ty >= 0 && tx < mw && ty < mh {
                slot[map.tiles[(ty * mw + tx) as usize] as usize * 16]
            } else {
                slot[outside as usize * 16]
            };
            let t = &tex[k as usize * STRIDE..];
            let mut c = match level {
                0 => t[(((fy >> 11) & 31) as usize) * T7 + ((fx >> 11) & 31) as usize],
                1 => t[T7 * T7 + (((fy >> 13) & 7) as usize) * T7S + ((fx >> 13) & 7) as usize],
                _ => t[STRIDE - 1],
            };
            if ft > 0 {
                c = mix(c, SKY_LOW, ft);
            }
            s.blend(x, y, c, 255);
            fx = fx.wrapping_add(dx);
            fy = fy.wrapping_add(dy);
        }
    }
}

/// Cielo del Mode 7: sfumatura, nuvole e due file di monti che ruotano con la telecamera.
fn sky7<S: Surface + ?Sized>(s: &mut S, v: &V7, cam: &Cam7, frame: u32) {
    let (w, hz) = (s.width(), v.hz.min(s.height()));
    for y in 0..hz.max(0) {
        s.fill_rect(0, y, w, 1, mix(SKY_TOP, SKY_LOW, (y * 255 / hz.max(1)) as u32));
    }
    if hz <= 0 {
        return;
    }
    // Azimut del pixel x: angolo + scostamento / focale (approssimato, basta per lo sfondo).
    let az = |x: f32| cam.angle + (x - v.cx) / v.focal;
    let mut g = G::new(s);
    g.set_clip(0, 0, w, hz);
    let u = hz as f32 / 90.0;
    for i in 0..6 {
        let a0 = i as f32 * TAU / 6.0 + frame as f32 * 0.0006;
        let mut da = (a0 - cam.angle) % TAU;
        if da > PI {
            da -= TAU;
        } else if da < -PI {
            da += TAU;
        }
        let x = v.cx + da * v.focal;
        let y = hz as f32 * (0.22 + 0.12 * ((i * 7) % 3) as f32);
        if x < -60.0 * u || x > w as f32 + 60.0 * u {
            continue;
        }
        for &(dx, dy, r) in &[(-9.0, 1.0, 5.0), (0.0, -1.5, 7.0), (9.0, 0.5, 5.5), (16.0, 2.0, 3.5)] {
            g.e(x + dx * u, y + dy * u, r * u * 1.4, r * u * 0.8);
        }
        g.go(WHITE, 190);
    }
    for (amp, base, col, fr) in [(16.0, 0.0, mix(SKY_LOW, 0x7088B4, 110), 5.0), (8.0, 0.0, mix(SKY_LOW, 0x5A8278, 120), 11.0)] {
        let n = 40;
        g.mv(-2.0, hz as f32 + 1.0);
        for i in 0..=n {
            let x = i as f32 * w as f32 / n as f32;
            let a = az(x);
            let t = 0.55 * sin(a * fr) + 0.3 * sin(a * fr * 2.3 + 1.7) + 0.15 * sin(a * fr * 5.1 + 0.4);
            g.ln(x, hz as f32 - (base + amp * (0.6 + 0.4 * t)) * u);
        }
        g.ln(w as f32 + 2.0, hz as f32 + 1.0);
        g.cl();
        g.go(col, 255);
    }
}

/// Sprite in piedi di una tile alta, base in (0, 0), 16 unità = una tile.
fn sprite<S: Surface + ?Sized>(g: &mut G<S>, art: &str, c: u32, f: u32) {
    match art {
        "albero" => {
            tree(g, c, -8.0, -13.6 * 1.6, 1.6);
        }
        "montagna" => {
            g.pg(&[(-12.0, 0.0), (0.0, -26.0), (12.0, 0.0)]);
            g.go(lt(c, 15), 255);
            g.pg(&[(0.0, -26.0), (12.0, 0.0), (1.5, 0.0)]);
            g.go(dk(c, 45), 255);
            g.pg(&[(0.0, -26.0), (4.0, -18.0), (2.0, -19.0), (0.5, -16.5), (-1.6, -19.2), (-3.4, -17.4)]);
            g.go(0xF4F6FA, 255);
        }
        "muro" => {
            g.fr(-8.3, -14.0, 16.6, 14.0, dk(c, 70));
            for row in 0..4 {
                let y = -14.0 + row as f32 * 3.5;
                let off = if row % 2 == 0 { -8.3 } else { -12.3 };
                for i in 0..3 {
                    g.r(off + i as f32 * 8.0 + 0.4, y + 0.4, 7.2, 2.7, 0.5);
                }
            }
            g.go(c, 255);
            g.r(-8.3, -16.0, 16.6, 2.2, 0.4);
            g.go(lt(c, 45), 255);
        }
        "casa" => {
            g.fr(-8.3, -14.0, 16.6, 14.0, c);
            g.r(-8.3, -14.0, 16.6, 1.6, 0.0);
            g.go(0x6B4A2E, 255);
            g.r(-3.4, -11.0, 6.8, 6.4, 0.6);
            g.go(0x5A3D22, 255);
            g.r(-2.6, -10.2, 5.2, 4.8, 0.3);
            g.go(0xFFD98A, 255);
            g.r(-8.3, -2.0, 16.6, 2.0, 0.0);
            g.go(0x8A8F9C, 255);
        }
        "tetto" => {
            let save = (g.ox, g.oy);
            g.ox -= 8.0 * g.ax;
            g.oy -= 26.0 * g.ay;
            roof(g, c, 0.0, 12.0);
            (g.ox, g.oy) = save;
            g.r(-8.6, -15.0, 17.2, 1.6, 0.6);
            g.go(dk(c, 70), 255);
        }
        "cristallo" => crystals(g, c, f, -8.0, 0.0, 1.0),
        "pozzo" => well(g, c, 0.0, 0.0, 1.0),
        _ => {}
    }
}

/// Tile alte del Mode 7 (alberi, monti, case, muri, cristalli, pozzi) come sprite verticali
/// in scala, dal più lontano al più vicino. I personaggi li disegna il chiamante con
/// `project` + `figure` (dopo questa funzione, o in ordine di distanza).
pub fn mode7_billboards<S: Surface + ?Sized>(s: &mut S, p: &Project, map: &Map, cam: &Cam7, frame: u32) {
    let (w, h) = (s.width(), s.height());
    let v = V7::new(cam, w, h);
    let r = FAR as i32 + 1;
    let (x0, x1) = ((v.ex as i32 - r).max(0), (v.ex as i32 + r).min(map.w as i32));
    let (y0, y1) = ((v.ey as i32 - r).max(0), (v.ey as i32 + r).min(map.h as i32));
    let mut list: Vec<(f32, f32, f32, f32, u8)> = Vec::new();
    for ty in y0..y1 {
        for tx in x0..x1 {
            let ch = map.tiles[(ty * map.w as i32 + tx) as usize];
            if billboard(p.tile_def(ch).0).is_none() {
                continue;
            }
            if let Some((sx, sy, sc, d)) = v.project(tx as f32 + 0.5, ty as f32 + 0.5) {
                if d < FAR && sc > 1.0 && sx > -sc * 1.6 && sx < w as f32 + sc * 1.6 && sy - sc * 2.0 < h as f32 {
                    list.push((d, sx, sy, sc, ch));
                }
            }
        }
    }
    list.sort_unstable_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(core::cmp::Ordering::Equal));
    let mut g = G::new(s);
    for (d, sx, sy, sc, ch) in list {
        let (art, _, col) = p.tile_def(ch);
        g.at(sx, sy, sc / 16.0);
        g.fog = SKY_LOW;
        g.fog_t = fog7(d);
        sprite(&mut g, art, base_color(art, col), frame);
    }
}

// ---------------------------------------------------------------- fondali

/// Strato di un fondale; coordinate in frazioni dello schermo, velocità in px per fotogramma.
#[derive(Clone, Copy)]
enum Ly {
    /// Cielo: alto, basso.
    Sky(u32, u32),
    /// Sole o luna: x, y, raggio (frazione dell'altezza), colore.
    Sun(f32, f32, f32, u32),
    /// Stelle che brillano.
    Stars(u32),
    /// Nuvole: colore, y, velocità.
    Clouds(u32, f32, f32),
    /// Colline: colore, y, ampiezza, frequenza, velocità.
    Hills(u32, f32, f32, f32, f32),
    /// Abeti: colore, y della base, altezza, velocità.
    Pines(u32, f32, f32, f32),
    /// Mare con onde: colore, y.
    Sea(u32, f32),
    /// Castello in controluce: colore, y della base.
    Castle(u32, f32),
    /// Stalattiti e stalagmiti: colore, lunghezza.
    Drips(u32, f32),
    /// Cristalli luminosi a terra.
    Gems(u32),
}

const BACKDROPS: &[(&str, &[Ly])] = &[
    (
        "prato",
        &[
            Ly::Sky(0x5FA8E8, 0xDDF1FF),
            Ly::Sun(0.8, 0.2, 0.07, 0xFFF3C4),
            Ly::Clouds(WHITE, 0.2, 0.15),
            Ly::Hills(0x9CCFB0, 0.55, 0.07, 1.5, 0.1),
            Ly::Hills(0x6DB872, 0.68, 0.05, 2.2, 0.3),
            Ly::Hills(0x4A9A50, 0.82, 0.04, 3.0, 0.6),
        ],
    ),
    (
        "foresta",
        &[
            Ly::Sky(0x8ECDB8, 0xEAF5DA),
            Ly::Sun(0.25, 0.18, 0.06, 0xFFF6D0),
            Ly::Pines(0x9CC7A8, 0.6, 0.22, 0.1),
            Ly::Hills(0x9CC7A8, 0.6, 0.01, 2.0, 0.1),
            Ly::Pines(0x5C9470, 0.76, 0.3, 0.3),
            Ly::Hills(0x5C9470, 0.76, 0.01, 2.0, 0.3),
            Ly::Hills(0x3E6E48, 0.9, 0.02, 2.0, 0.6),
            Ly::Pines(0x24482F, 1.02, 0.45, 0.7),
        ],
    ),
    ("grotta", &[Ly::Sky(0x14111E, 0x2C2540), Ly::Drips(0x3A3350, 0.28), Ly::Hills(0x221D30, 0.86, 0.03, 3.0, 0.0), Ly::Gems(0x7FDBFF)]),
    (
        "castello",
        &[
            Ly::Sky(0x40306E, 0xF6A65E),
            Ly::Sun(0.3, 0.52, 0.1, 0xFFD27A),
            Ly::Hills(0x7A4E7A, 0.7, 0.05, 1.5, 0.1),
            Ly::Castle(0x3A2550, 0.74),
            Ly::Hills(0x2E1F40, 0.88, 0.03, 2.5, 0.3),
        ],
    ),
    (
        "notte",
        &[
            Ly::Sky(0x070B24, 0x283A78),
            Ly::Stars(90),
            Ly::Sun(0.76, 0.2, 0.07, 0xF4F1DE),
            Ly::Hills(0x1E2A55, 0.7, 0.06, 1.7, 0.1),
            Ly::Pines(0x101833, 0.94, 0.3, 0.3),
        ],
    ),
    (
        "mare",
        &[
            Ly::Sky(0x6CB8F2, 0xE3F5FF),
            Ly::Sun(0.22, 0.2, 0.06, 0xFFF3C4),
            Ly::Clouds(WHITE, 0.24, 0.2),
            Ly::Hills(0x8FB8C8, 0.58, 0.03, 1.2, 0.05),
            Ly::Sea(0x2F7FD0, 0.6),
        ],
    ),
];

/// Nomi dei fondali disponibili.
pub fn backdrops() -> impl Iterator<Item = &'static str> {
    BACKDROPS.iter().map(|b| b.0)
}

/// Fondale a strati per cutscene e battaglie (`prato`, `foresta`, `grotta`, `castello`,
/// `notte`, `mare`; sconosciuto = prato). `frame` fa scorrere gli strati a velocità diverse.
pub fn backdrop<S: Surface + ?Sized>(s: &mut S, w: i32, h: i32, kind: &str, frame: u32) {
    let layers = BACKDROPS.iter().find(|b| b.0 == kind).unwrap_or(&BACKDROPS[0]).1;
    let (wf, hf, t) = (w as f32, h as f32, frame as f32);
    let mut g = G::new(s);
    g.set_clip(0, 0, w, h);
    for l in layers {
        match *l {
            Ly::Sky(a, b) => {
                for y in 0..h {
                    g.s.fill_rect(0, y, w, 1, mix(a, b, (y * 255 / h.max(1)) as u32));
                }
            }
            Ly::Sun(x, y, r, c) => {
                let (x, y, r) = (x * wf, y * hf, r * hf);
                for (k, a) in [(2.6, 22), (1.8, 40)] {
                    g.e(x, y, r * k, r * k);
                    g.go(c, a);
                }
                g.e(x, y, r, r);
                g.go(c, 255);
                g.e(x - r * 0.3, y - r * 0.2, r * 0.25, r * 0.2);
                g.e(x + r * 0.35, y + r * 0.3, r * 0.18, r * 0.15);
                g.go(dk(c, 20), 70);
            }
            Ly::Stars(n) => {
                for i in 0..n {
                    let (x, y) = (rnd(i, 1) * wf, rnd(i, 2) * hf * 0.65);
                    let tw = 0.5 + 0.5 * sin(t * 0.1 + i as f32);
                    let r = 0.6 + rnd(i, 3) * 1.0;
                    g.e(x, y, r, r);
                    g.go(WHITE, (90.0 + 160.0 * tw) as u8);
                }
            }
            Ly::Clouds(c, y, sp) => {
                for i in 0..4 {
                    let span = wf + 160.0;
                    let x = (rnd(i, 5) * span + t * sp * (1.0 + i as f32 * 0.3)) % span - 80.0;
                    let yy = (y + rnd(i, 6) * 0.12) * hf;
                    let k = hf / 180.0 * (0.8 + rnd(i, 7) * 0.6);
                    for &(dx, dy, r) in &[(-14.0, 2.0, 9.0), (0.0, -3.0, 13.0), (15.0, 1.0, 10.0), (26.0, 4.0, 6.0)] {
                        g.e(x + dx * k, yy + dy * k, r * k * 1.3, r * k * 0.8);
                    }
                    g.go(c, 220);
                }
            }
            Ly::Hills(c, y, amp, fr, sp) => {
                let n = 40;
                g.mv(-2.0, hf + 2.0);
                for i in 0..=n {
                    let x = i as f32 * wf / n as f32;
                    let a = (x + t * sp) / wf * TAU * fr;
                    g.ln(x, (y + amp * (0.6 * sin(a) + 0.4 * sin(a * 2.3 + 1.7))) * hf);
                }
                g.ln(wf + 2.0, hf + 2.0);
                g.cl();
                g.go(c, 255);
            }
            Ly::Pines(c, y, ht, sp) => {
                let size = ht * hf;
                let gap = size * 0.42;
                let off = (t * sp) % gap;
                let mut i = 0;
                let mut x = -gap - off;
                while x < wf + gap {
                    let k = hash(((x + off) / gap) as i32 + (t * sp / gap) as i32, 3, (ht * 100.0) as u32);
                    let hh = size * (0.7 + (k % 100) as f32 / 330.0);
                    let by = y * hf + (k % 7) as f32 * hf * 0.004;
                    for j in 0..3 {
                        let ty = by - hh * (0.25 + j as f32 * 0.25);
                        let wdt = hh * (0.32 - j as f32 * 0.07);
                        g.pg(&[(x - wdt, ty + hh * 0.28), (x, ty - hh * 0.25), (x + wdt, ty + hh * 0.28)]);
                    }
                    g.r(x - hh * 0.03, by - hh * 0.1, hh * 0.06, hh * 0.12, 0.0);
                    x += gap;
                    i += 1;
                    if i % 12 == 0 {
                        g.go(c, 255);
                    }
                }
                g.go(c, 255);
            }
            Ly::Sea(c, y) => {
                let y0 = (y * hf) as i32;
                for yy in y0.max(0)..h {
                    let k = ((yy - y0) * 255 / (h - y0).max(1)) as u32;
                    g.s.fill_rect(0, yy, w, 1, mix(lt(c, 40), dk(c, 50), k));
                }
                for i in 0..14 {
                    let yy = y * hf + (rnd(i, 8) * rnd(i, 8)) * (hf - y * hf);
                    let len = 10.0 + (yy - y * hf) * 0.35;
                    let x = (rnd(i, 9) * (wf + 80.0) + t * 0.4 * (1.0 + rnd(i, 10))) % (wf + 80.0) - 40.0;
                    g.rb(&[(x - len, yy), (x - len * 0.5, yy - len * 0.06), (x, yy), (x + len * 0.5, yy - len * 0.06), (x + len, yy)], 1.0 + len * 0.02);
                    g.go(WHITE, 120);
                }
            }
            Ly::Castle(c, y) => {
                let (cx, by, u) = (wf * 0.62, y * hf, hf / 180.0);
                let towers: [(f32, f32, f32); 5] = [(-34.0, 8.0, 44.0), (-17.0, 10.0, 60.0), (0.0, 12.0, 78.0), (17.0, 10.0, 60.0), (34.0, 8.0, 44.0)];
                g.r(cx - 40.0 * u, by - 34.0 * u, 80.0 * u, 34.0 * u, 0.0);
                for &(dx, tw, th) in &towers {
                    let (x0, x1, top) = (cx + (dx - tw / 2.0) * u, cx + (dx + tw / 2.0) * u, by - th * u);
                    g.r(x0, top, x1 - x0, th * u, 0.0);
                    g.pg(&[(x0 - 1.5 * u, top), ((x0 + x1) / 2.0, top - tw * 1.3 * u), (x1 + 1.5 * u, top)]);
                }
                for i in 0..8 {
                    g.r(cx + (-40.0 + i as f32 * 10.4) * u, by - 38.0 * u, 5.0 * u, 4.0 * u, 0.0);
                }
                g.go(c, 255);
                for &(dx, _, th) in &towers {
                    g.r(cx + (dx - 1.2) * u, by - th * u * 0.7, 2.4 * u, 4.0 * u, 1.2 * u);
                }
                g.go(0xFFD27A, 230);
            }
            Ly::Drips(c, len) => {
                for i in 0..18 {
                    let x = (i as f32 + rnd(i, 11) * 0.6) * wf / 17.0;
                    let l = len * hf * (0.4 + rnd(i, 12) * 0.8);
                    let wd = wf / 40.0 * (0.6 + rnd(i, 13));
                    g.pg(&[(x - wd, -1.0), (x + wd, -1.0), (x + wd * 0.1, l)]);
                    if i % 2 == 0 {
                        let l2 = l * 0.5;
                        g.pg(&[(x - wd, hf + 1.0), (x + wd, hf + 1.0), (x, hf - l2)]);
                    }
                }
                g.go(c, 255);
                for i in 0..18 {
                    let x = (i as f32 + rnd(i, 11) * 0.6) * wf / 17.0;
                    let l = len * hf * (0.4 + rnd(i, 12) * 0.8);
                    let ph = (t * 0.02 + rnd(i, 14) * 3.0) % 1.0;
                    if i % 3 == 0 {
                        g.e(x, l + ph * hf * 0.5, 1.2, 1.8);
                    }
                }
                g.go(0x7FA8D8, 160);
            }
            Ly::Gems(c) => {
                for i in 0..5 {
                    let x = (0.1 + i as f32 * 0.2 + rnd(i, 15) * 0.08) * wf;
                    let k = hf / 220.0 * (0.8 + rnd(i, 16) * 0.6);
                    crystals(&mut g, c, frame + i * 7, x - 8.0 * k, hf * (0.95 + rnd(i, 17) * 0.04), k);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::{merge, parse};
    use crate::presets;

    fn proj() -> Project {
        let mut p = parse(&presets::starter("x")).unwrap();
        merge(&mut p, &presets::map_template("isola", "isola").unwrap()).unwrap();
        p
    }

    #[test]
    fn tile_stays_in_cell() {
        let p = proj();
        for t in presets::TILES {
            let mut buf = vec![0x123456u32; 64 * 64];
            let mut s = Px { px: &mut buf, w: 64, h: 64 };
            tile(&mut s, &p, t.ch, 16, 16, 32, 7);
            for y in 0..64 {
                for x in 0..64 {
                    let inside = (16..48).contains(&x) && (16..48).contains(&y);
                    let v = buf[y * 64 + x];
                    assert!(inside || v == 0x123456, "{} sborda in {x},{y}", t.art);
                    if inside {
                        assert_ne!(v, 0x123456, "{} lascia un buco in {x},{y}", t.art);
                    }
                }
            }
        }
    }

    #[test]
    fn mode7_projection() {
        let cam = Cam7::follow(10.5, 6.5);
        let (w, h) = (320, 240);
        let (x, y, sc) = project(&cam, w, h, cam.x, cam.y).unwrap();
        assert!((x - w / 2).abs() <= 1, "{x}");
        assert!(y > h * 2 / 3 && y < h, "{y}");
        assert!(sc > 8.0);
        // Più lontano = più in alto e più piccolo; dietro la telecamera = niente.
        let (_, y2, sc2) = project(&cam, w, h, cam.x, cam.y - 5.0).unwrap();
        assert!(y2 < y && sc2 < sc);
        assert!(project(&cam, w, h, cam.x, cam.y + 30.0).is_none());
        // Ruotata di 90° (guarda a est): un punto a est del bersaglio sale verso l'orizzonte.
        let mut e = cam;
        e.angle = PI / 2.0;
        let (xe, ye, _) = project(&e, w, h, cam.x + 3.0, cam.y).unwrap();
        assert!((xe - w / 2).abs() <= 1 && ye < y);
    }

    #[test]
    fn everything_draws() {
        let p = proj();
        let map = p.map("isola").unwrap();
        let mut buf = vec![0u32; 320 * 200];
        let mut s = Px { px: &mut buf, w: 320, h: 200 };
        let cam = Cam7::follow(12.0, 8.0);
        mode7(&mut s, &p, map, &cam, 3);
        mode7_billboards(&mut s, &p, map, &cam, 3);
        map_tiles(&mut s, &p, map, -40, -20, 24, 3);
        for l in presets::LOOKS {
            for d in [Dir::Down, Dir::Up, Dir::Left, Dir::Right] {
                figure(&mut s, &p, l.id, d, true, 50, 60, 40);
            }
            monster(&mut s, &p, l.id, 150, 150, 120, 5);
            portrait(&mut s, &p, l.id, 250, 10, 60);
        }
        for k in backdrops().chain(core::iter::once("??")) {
            backdrop(&mut s, 320, 200, k, 9);
        }
        panel(&mut s, 10, 10, 200, 80);
        bar(&mut s, 20, 100, 100, 8, 30, 40, HP);
        cursor(&mut s, 0, 0, 24);
        chest(&mut s, 0, 0, 32, true);
        sign(&mut s, 0, 0, 32);
        door_marker(&mut s, 0, 0, 32, 4);
        assert!(buf.iter().any(|&c| c != 0));
    }
}
