//! Un file di caratteri letto per intero: nomi, peso, misure e disegni, come li chiede DirectWrite.
use crate::com::Alien;
use crate::font::{fatten, slice, walk};
use crate::raster::{Mask, Raster};
use crate::ttf::Font;
use crate::*;

/// Da dove viene: un percorso o un segno del programma, e chi lo sa aprire.
#[derive(PartialEq)]
pub struct Source {
    pub key: Vec<u8>,
    pub loader: Alien,
}

/// Le misure (`DWRITE_FONT_METRICS1`), in unità del carattere.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Metrics {
    pub upem: u16,
    pub asc: u16,
    pub desc: u16,
    pub gap: i16,
    pub cap: u16,
    pub x: u16,
    under: [i16; 2],
    strike: [i16; 2],
    boxed: [i16; 4],
    sub: [i16; 4],
    sup: [i16; 4],
    typo: i32,
}

pub struct Data {
    pub d: &'static [u8],
    pub font: Font<'static>,
    pub from: Source,
    /// Chi tiene i byte finché servono: il flusso del programma e il suo segno per ridarglieli.
    pub held: Option<(Alien, usize)>,
    pub m: Metrics,
    pub glyphs: u16,
    pub weight: u32,
    pub stretch: u32,
    pub italic: bool,
    pub mono: bool,
}

impl Drop for Data {
    fn drop(&mut self) {
        if let Some((s, k)) = &self.held {
            // SAFETY: `IDWriteFontFileStream::ReleaseFileFragment` col segno avuto da `ReadFileFragment`.
            unsafe { call!(s.0, 4, (*k => usize) -> ()) }
        }
    }
}

type P = (f32, f32);
/// Una trasformazione (`DWRITE_MATRIX`).
pub type Matrix = [f32; 6];

impl Data {
    pub fn new(d: &'static [u8], from: Source, held: Option<(Alien, usize)>) -> Option<Data> {
        let font = Font::parse(d)?;
        let t = |tag: &[u8; 4]| slice(d, tag).unwrap_or_default();
        let (head, os2, post, hhea, maxp) = (t(b"head"), t(b"OS/2"), t(b"post"), t(b"hhea"), t(b"maxp"));
        let g = |t: &[u8], o: usize| t.get(o..o + 2).map_or(0, |b| i16::from_be_bytes([b[0], b[1]]));
        let g4 = |t: &[u8], o: usize| [g(t, o), g(t, o + 2), g(t, o + 4), g(t, o + 6)];
        let typo = g(os2, 62) & 0x80 != 0;
        let (asc, desc) = match () {
            _ if typo => (g(os2, 68), -g(os2, 70)),
            _ if os2.len() >= 78 => (g(os2, 74), g(os2, 76)),
            _ => (g(hhea, 4), -g(hhea, 6)),
        };
        let gap = if typo { g(os2, 72) } else { (g(hhea, 8) as i32 - (asc as i32 + desc as i32 - (g(hhea, 4) as i32 - g(hhea, 6) as i32))).max(0) as i16 };
        let or = |v: i16, k: i32| if v > 0 { v as u16 } else { (font.upem * k / 1000) as u16 };
        let (s, u) = (g4(os2, 10), g4(os2, 18));
        let m = Metrics {
            upem: font.upem as u16, asc: asc as u16, desc: desc as u16, gap, cap: or(g(os2, 88), 716), x: or(g(os2, 86), 519),
            under: [g(post, 8), g(post, 10)], strike: [g(os2, 28), g(os2, 26)], boxed: { let b = g4(head, 36); [b[0], b[3], b[2], b[1]] },
            sub: [s[2], -s[3], s[0], s[1]], sup: [u[2], u[3], u[0], u[1]], typo: typo as i32,
        };
        let weight = if os2.len() > 6 { (g(os2, 4) as u32).clamp(1, 999) } else if g(head, 44) & 1 != 0 { 700 } else { 400 };
        let stretch = if os2.len() > 8 { (g(os2, 6) as u32).clamp(1, 9) } else { 5 };
        Some(Data { d, font, from, held, m, glyphs: g(maxp, 4) as u16, weight, stretch, italic: g(os2, 62) & 1 != 0 || g(head, 44) & 2 != 0, mono: g(post, 12) != 0 || g(post, 14) != 0 })
    }

    /// Il nome numero `n` della tabella dei nomi: quello inglese, o il primo che c'è.
    pub fn name(&self, n: u16) -> Option<Vec<u16>> {
        let t = slice(self.d, b"name")?;
        let g = |o: usize| t.get(o..o + 2).map_or(0, |b| u16::from_be_bytes([b[0], b[1]]));
        let store = g(4) as usize;
        let all = (0..g(2) as usize).map(|i| 6 + 12 * i).filter(|&r| g(r + 6) == n);
        let r = all.min_by_key(|&r| match (g(r), g(r + 4)) { (3, 0x409) => 0, (3, _) => 1, (0, _) => 2, _ => 3 })?;
        let b = t.get(store + g(r + 10) as usize..)?.get(..g(r + 8) as usize)?;
        Some(if g(r) == 1 { b.iter().map(|&c| c as u16).collect() } else { b.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect() })
    }

    /// Riquadro di un disegno (sinistra, sotto, destra, sopra).
    pub fn extent(&self, g: u16) -> [i32; 4] {
        let Some(o) = self.font.glyph(g) else { return [0; 4] };
        o.pts[..o.n].iter().fold([i32::MAX, i32::MAX, i32::MIN, i32::MIN], |b, p| [b[0].min(p.x), b[1].min(p.y), b[2].max(p.x), b[3].max(p.y)])
    }

    /// I tratti di un disegno alto `em`, con la `y` in giù; `f` come in `walk`.
    pub fn trace(&self, g: u16, em: f32, slant: bool, f: impl FnMut(bool, P, Option<P>, P)) {
        let (k, s) = (em / self.font.upem as f32, if slant { 0.2 } else { 0.0 });
        if let Some(o) = self.font.glyph(g) {
            walk(&o, |x, y| ((x as f32 + y as f32 * s) * k, -y as f32 * k), f);
        }
    }

    /// Una fila di disegni in punti di grigio: ognuno al suo posto, alti `em`, poi tutto passato per `t`.
    pub fn ink(&self, run: &[(u16, P)], em: f32, sims: u32, t: &Matrix) -> Mask {
        let at = |o: P, p: P| { let (x, y) = (p.0 + o.0, p.1 + o.1); (x * t[0] + y * t[2] + t[4], x * t[1] + y * t[3] + t[5]) };
        let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        let each = |f: &mut dyn FnMut(P, Option<P>, P)| run.iter().for_each(|&(g, o)| self.trace(g, em, sims & 2 != 0, |_, a, c, z| f(at(o, a), c.map(|c| at(o, c)), at(o, z))));
        each(&mut |a, c, z| [a, c.unwrap_or(a), z].iter().for_each(|p| b = [b[0].min(p.0), b[1].min(p.1), b[2].max(p.0), b[3].max(p.1)]));
        if b[0] > b[2] {
            return Mask::default();
        }
        // Il grassetto che il carattere non ha: gli stessi tratti, più larghi.
        let fat = if sims & 1 != 0 { em * libm::fabsf(t[0]).max(libm::fabsf(t[1])) / 22.0 } else { 0.0 };
        let (ox, oy) = (libm::floorf(b[0]) as i32 - 1, libm::floorf(b[1]) as i32 - 1);
        let (w, h) = ((libm::ceilf(b[2] + fat) as i32 - ox + 2).clamp(1, 8192), (libm::ceilf(b[3]) as i32 - oy + 2).clamp(1, 8192));
        let mut r = Raster::new(w as usize, h as usize);
        let p = |p: P| (p.0 - ox as f32, p.1 - oy as f32);
        each(&mut |a, c, z| {
            let (a, z) = (p(a), p(z));
            match c.map(p) { Some(c) => r.quad(a.0, a.1, c.0, c.1, z.0, z.1), None => r.line(a.0, a.1, z.0, z.1) }
        });
        let mut m = r.mask(ox, oy);
        fatten(&mut m, fat);
        m
    }
}
