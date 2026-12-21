//! Caratteri delle pagine: quale file disegna ogni lettera, quanto avanza, la sua maschera.

use crate::sheet::ceil;
use alloc::vec::Vec;
use haiku_gui::ttf::{Font, Glyph};
use web::layout::{Face, TextMeasure};
use web::raster::{Mask, Raster};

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
    /// Maschera a `px` pixel per em con la penna spostata di `dx` px; `(0, 0)` è la penna sulla
    /// linea di base.
    pub fn mask(&self, px: f32, dx: f32) -> Mask {
        let Some(g) = self.font.glyph(self.gid) else { return Mask::default() };
        let sc = px / self.font.upem as f32;
        let skew = if self.skew { 0.2 } else { 0.0 };
        let by = px * self.heavy;
        let mut m = outline(&g, sc, skew, dx, by);
        if by > 0.0 {
            thicken(&mut m, by);
        }
        m
    }
}

/// Riempie i contorni quadratici di un glifo; `room` px liberi a destra.
fn outline(g: &Glyph, sc: f32, skew: f32, dx: f32, room: f32) -> Mask {
    let pts: Vec<(f32, f32, bool)> = g.pts[..g.n].iter().map(|p| {
        let y = p.y as f32 * sc;
        (p.x as f32 * sc + y * skew + dx, -y, p.on)
    }).collect();
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for p in &pts {
        (x0, y0, x1, y1) = (x0.min(p.0), y0.min(p.1), x1.max(p.0), y1.max(p.1));
    }
    let (ox, oy) = (-ceil(-x0) - 1, -ceil(-y0) - 1);
    let (w, h) = (ceil(x1 + room) - ox + 1, ceil(y1) - oy + 1);
    if !(1..=4096).contains(&w) || !(1..=4096).contains(&h) {
        return Mask::default();
    }
    let mut r = Raster::new(w as usize, h as usize);
    let at = |p: (f32, f32)| (p.0 - ox as f32, p.1 - oy as f32);
    let mid = |a: (f32, f32), b: (f32, f32)| ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
    let mut s = 0;
    for &e in &g.ends[..g.nc] {
        let c = &pts[s..=e];
        s = e + 1;
        let n = c.len();
        if n < 2 {
            continue;
        }
        let p = |i: usize| at((c[i % n].0, c[i % n].1));
        // Si parte da un punto sulla curva o, se non ce n'è, a metà fra due fuori curva.
        let on = c.iter().position(|p| p.2);
        let (start, i0) = on.map_or_else(|| (mid(p(n - 1), p(0)), 0), |i| (p(i), i + 1));
        let (mut from, mut ctl): ((f32, f32), Option<(f32, f32)>) = (start, None);
        for i in i0..i0 + n {
            let q = p(i);
            let to = match (c[i % n].2, ctl) {
                (true, _) => q,
                (false, Some(c)) => mid(c, q),
                (false, None) => {
                    ctl = Some(q);
                    continue;
                }
            };
            match ctl.take() {
                Some(c) => r.quad(from.0, from.1, c.0, c.1, to.0, to.1),
                None => r.line(from.0, from.1, to.0, to.1),
            }
            from = to;
            if !c[i % n].2 {
                ctl = Some(q);
            }
        }
        match ctl {
            Some(c) => r.quad(from.0, from.1, c.0, c.1, start.0, start.1),
            None => r.line(from.0, from.1, start.0, start.1),
        }
    }
    r.mask(ox, oy)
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
