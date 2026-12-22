//! Caratteri delle pagine: quale file disegna ogni lettera, quanto avanza, la sua maschera.

use crate::sheet::ceil;
use alloc::vec::Vec;
use haiku_gui::ttf::{Font, Glyph};
use web::font::WebFont;
use web::image::ImageCache;
use web::layout::{Face, TextMeasure};
use web::raster::{Mask, Raster};
use web::svg::path::{Path, Seg};
use web::svg::Glyphs;

/// Caratteri TrueType di sistema per le pagine, dati da chi usa il Browser. Quelli vuoti cadono sul
/// carattere di `gui`.
#[derive(Clone, Copy, Default)]
pub struct Faces {
    /// Senza grazie, normale e semigrassetto.
    pub sans: &'static [u8],
    pub semi: &'static [u8],
    pub serif: &'static [u8],
    pub mono: &'static [u8],
    /// Riserve per i segni che mancano agli altri (simboli, emoji).
    pub extra: &'static [&'static [u8]],
    /// Spazio in più (em) dopo ogni lettera di `sans` e `semi`: avvicina la larghezza a quella dei
    /// caratteri per cui i siti sono disegnati.
    pub track: f32,
}

/// Lettera pronta da disegnare: il glifo, il suo carattere, quanto avanza (em) e i ritocchi per il
/// peso (em in più per asta) e l'inclinazione che al carattere mancano.
pub struct Sign<'a> {
    pub font: Font<'a>,
    pub gid: u16,
    pub adv: f32,
    pub heavy: f32,
    pub skew: bool,
}

impl Faces {
    /// Chi disegna `c`: il carattere web, quello di sistema della famiglia, poi le riserve.
    /// `own`: peso del carattere web e se è già corsivo.
    pub fn sign<'a>(&self, c: char, face: Face, web: Option<&'a [u8]>, own: (u16, bool)) -> Option<Sign<'a>> {
        let c = if matches!(c, '\u{a0}' | '\u{2000}'..='\u{200a}' | '\u{202f}' | '\u{3000}' | '\t') { ' ' } else { c };
        let sys = match (face.kind, face.weight >= 6) {
            (2, _) => self.mono,
            (1, _) => self.serif,
            (_, true) => self.semi,
            _ => self.sans,
        };
        let files = [sys, self.sans, self.mono, self.serif].into_iter().chain(self.extra.iter().copied());
        let mut first = None;
        for (i, d) in web.into_iter().chain(files.map(|d| -> &'a [u8] { d })).enumerate() {
            let is_web = web.is_some() && i == 0;
            let Some(font) = Font::parse(d).or_else(|| if is_web { None } else { haiku_gui::fonts_test::ui_font() }) else { continue };
            let gid = font.glyph_id(c as u32);
            if gid == 0 && first.is_some() {
                continue;
            }
            let ours = !d.is_empty() && (d.as_ptr() == self.sans.as_ptr() || d.as_ptr() == self.semi.as_ptr());
            let has = if is_web { own.0 as i32 } else if !d.is_empty() && d.as_ptr() == self.semi.as_ptr() { 600 } else { 400 };
            let s = Sign {
                font,
                gid,
                adv: font.advance(gid) as f32 / font.upem as f32 + if ours && !is_web { self.track } else { 0.0 },
                // Le aste crescono di circa 1,5 centesimi di em ogni 100 di peso.
                heavy: (face.weight as i32 * 100 - has).clamp(0, 300) as f32 * 1.5e-4,
                skew: face.italic && !(is_web && own.1),
            };
            if gid != 0 {
                return Some(s);
            }
            first = Some(s);
        }
        first
    }
}

impl TextMeasure for Faces {
    fn advance(&self, c: char, face: Face, web: Option<&[u8]>) -> f32 {
        self.sign(c, face, web, (400, false)).map_or(0.5, |s| s.adv)
    }

    fn metrics(&self, face: Face, web: Option<&[u8]>) -> (f32, f32, f32) {
        self.sign('x', face, web, (400, false)).map_or((0.8, 0.2, 0.2), |s| {
            let (f, u) = (&s.font, s.font.upem as f32);
            (f.ascender as f32 / u, -f.descender as f32 / u, f.line_gap.max(0) as f32 / u)
        })
    }
}

impl Sign<'_> {
    /// Contorno in em, con la penna nell'origine e y verso il basso.
    pub fn path(&self) -> Path {
        let k = 1.0 / self.font.upem as f32;
        let skew = if self.skew { 0.2 } else { 0.0 };
        self.font.glyph(self.gid).map_or_else(Path::default, |g| outline(&g, k, skew))
    }

    /// Maschera a `px` pixel per em con la penna spostata di `dx` px; `(0, 0)` è la penna sulla
    /// linea di base.
    pub fn mask(&self, px: f32, dx: f32) -> Mask {
        let path = self.path();
        let m = [px, 0.0, 0.0, px, dx, 0.0];
        let Some(b) = path.bounds(&m) else { return Mask::default() };
        let by = px * self.heavy;
        let (ox, oy) = (-ceil(-b[0]) - 1, -ceil(-b[1]) - 1);
        let (w, h) = (ceil(b[2] + by) - ox + 1, ceil(b[3]) - oy + 1);
        if !(1..=4096).contains(&w) || !(1..=4096).contains(&h) {
            return Mask::default();
        }
        let mut r = Raster::new(w as usize, h as usize);
        path.pour(&mut r, &[px, 0.0, 0.0, px, dx - ox as f32, -oy as f32]);
        let mut m = r.mask(ox, oy);
        if by > 0.0 {
            thicken(&mut m, by);
        }
        m
    }
}

/// Contorni quadratici di un glifo, `k` per unità del carattere.
fn outline(g: &Glyph, k: f32, skew: f32) -> Path {
    let pts: Vec<((f32, f32), bool)> = g.pts[..g.n].iter().map(|p| {
        let y = p.y as f32 * k;
        ((p.x as f32 * k + y * skew, -y), p.on)
    }).collect();
    let mid = |a: (f32, f32), b: (f32, f32)| ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
    let mut out = Path::default();
    let mut s = 0;
    for &e in &g.ends[..g.nc] {
        let c = &pts[s..=e];
        s = e + 1;
        let n = c.len();
        if n < 2 {
            continue;
        }
        // Si parte da un punto sulla curva o, se non ce n'è, a metà fra due fuori curva.
        let on = c.iter().position(|p| p.1);
        let (start, i0) = on.map_or_else(|| (mid(c[n - 1].0, c[0].0), 0), |i| (c[i].0, i + 1));
        out.0.push(Seg::Move(start));
        let mut ctl = None;
        for i in i0..i0 + n {
            let (q, on) = c[i % n];
            match (on, ctl) {
                (true, Some(a)) => out.0.push(Seg::Quad(a, q)),
                (true, None) => out.0.push(Seg::Line(q)),
                (false, Some(a)) => out.0.push(Seg::Quad(a, mid(a, q))),
                (false, None) => {}
            }
            ctl = (!on).then_some(q);
        }
        out.0.push(ctl.map_or(Seg::Close, |a| Seg::Quad(a, start)));
    }
    out
}

/// Carattere web di `face`, se la pagina ne ha uno.
pub fn web_font(images: Option<&ImageCache>, face: Face) -> Option<&WebFont> {
    images?.fonts.get((face.web as usize).wrapping_sub(1))
}

/// Caratteri di una pagina, per il testo dei disegni SVG.
pub struct Signs<'a> {
    pub faces: &'a Faces,
    pub images: Option<&'a ImageCache>,
}

impl Glyphs for Signs<'_> {
    fn glyph(&self, c: char, face: Face) -> Option<(Path, f32)> {
        let web = web_font(self.images, face);
        self.faces.sign(c, face, web.map(|f| f.data.as_slice()), web.map_or((400, false), |f| (f.drawn(), f.italic))).map(|s| (s.path(), s.adv))
    }

    fn metrics(&self, face: Face) -> (f32, f32) {
        let m = TextMeasure::metrics(self.faces, face, web_font(self.images, face).map(|f| f.data.as_slice()));
        (m.0, m.1)
    }
}

/// Grassetto finto: ogni pixel prende il più scuro dei `by` px alla sua sinistra.
fn thicken(m: &mut Mask, by: f32) {
    let (k, w) = (ceil(by).max(1) as usize, m.w.max(1) as usize);
    let part = ((by - (k - 1) as f32) * 256.0) as u32;
    for row in m.a.chunks_mut(w) {
        for x in (0..w).rev() {
            for d in 1..=k.min(x) {
                let v = row[x - d] as u32 * if d == k { part } else { 256 } >> 8;
                row[x] = row[x].max(v as u8);
            }
        }
    }
}
