//! Testo TrueType con antialiasing e cache dei glifi (per carattere, dimensione e peso).
//! Carta e luce, seconda edizione: testo Inter (latino, 400; Atkinson di `haiku-gui` se manca), titoli Source Serif 4,
//! spaziatura fissa JetBrains Mono.
use crate::raster::{Mask, Raster};
use alloc::{sync::Arc, vec, vec::Vec};
use haiku_browser::faces::{COMIC, MONO, SCRIPT, SERIF, TYPEWRITER};
use haiku_gui::ttf::Font;

static INTER: &[u8] = include_bytes!("../../fonts/Inter/Inter-Regular-Latin.ttf");
static INTER_SEMI: &[u8] = include_bytes!("../../fonts/Inter/Inter-SemiBold-Latin.ttf");
/// Inter leggerissimo (200), solo cifre e due punti: l'ora in grande.
static CIFRE: &[u8] = include_bytes!("../../fonts/Inter/Inter-ExtraLight-Cifre.ttf");

/// I caratteri che i programmi Windows trovano nella loro cartella, coi nomi che cerca `apps/huser`.
pub fn per_windows() -> [(&'static str, &'static [u8]); 5] {
    [("inter", INTER), ("interb", INTER_SEMI), ("mono", MONO), ("serif", SERIF), ("hand", COMIC)]
}

/// I file dietro `Face::Ui` e `Face::Title`: finiscono dentro i PDF di Carta.
pub fn per_pdf() -> [&'static [u8]; 3] {
    [INTER, SERIF, MONO]
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Face {
    Ui,
    /// Titoli con le grazie (Source Serif 4, OFL).
    Title,
    Mono,
    /// Macchina da scrivere (Courier Prime, OFL).
    Typewriter,
    /// Fumetto (Comic Neue, OFL).
    Comic,
    /// Corsivo a mano (Caveat, OFL).
    Script,
    /// Atkinson Hyperlegible (OFL), quello di `haiku-gui`: avvio e riserva dell'interfaccia.
    Hyper,
    /// Le cifre leggere dell'ora in grande (Inter 200).
    Ora,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Weight {
    Regular,
    Bold,
}

pub struct Glyph {
    pub mask: Arc<Mask>,
    /// Avanzo in 1/64 di pixel.
    pub adv64: i32,
}

/// I glifi già disegnati, in fila, e il posto di ognuno più uno in una tabella (sempre mezza vuota) dove la chiave dice da che
/// punto cercare: ogni lettera sullo schermo passa di qui a ogni fotogramma.
struct Cassa {
    dove: Vec<u32>,
    v: Vec<(u64, Glyph)>,
}

impl Cassa {
    /// Il posto del glifo; se non c'è, quello libero della tabella.
    fn cerca(&self, k: u64) -> Result<usize, usize> {
        let mut i = (k.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 32) as usize;
        loop {
            i &= self.dove.len().wrapping_sub(1);
            match self.dove.get(i) {
                None | Some(0) => return Err(i),
                Some(&n) if self.v[n as usize - 1].0 == k => return Ok(n as usize - 1),
                _ => i += 1,
            }
        }
    }

    fn metti(&mut self, k: u64, g: Glyph) -> usize {
        if self.v.len() * 2 >= self.dove.len() {
            self.dove = vec![0; (self.dove.len() * 2).max(512)];
            for n in 0..self.v.len() {
                let i = self.cerca(self.v[n].0).unwrap_or_else(|i| i);
                self.dove[i] = n as u32 + 1;
            }
        }
        let i = self.cerca(k).unwrap_or_else(|i| i);
        self.v.push((k, g));
        self.dove[i] = self.v.len() as u32;
        self.v.len() - 1
    }
}

pub struct Fonts {
    ui: Option<Font<'static>>,
    /// Inter semigrassetto (600): il «grassetto» dell'interfaccia.
    semi: Option<Font<'static>>,
    title: Option<Font<'static>>,
    mono: Option<Font<'static>>,
    typewriter: Option<Font<'static>>,
    comic: Option<Font<'static>>,
    script: Option<Font<'static>>,
    hyper: Option<Font<'static>>,
    cifre: Option<Font<'static>>,
    cassa: Cassa,
    /// Terminale: il testo va nelle celle, una lettera per cella (`celle.rs`).
    pub celle: Option<crate::celle::Celle>,
}

impl Default for Fonts {
    fn default() -> Self {
        Self::new()
    }
}

impl Fonts {
    pub fn new() -> Fonts {
        Fonts {
            ui: Font::parse(INTER).or_else(haiku_gui::fonts_test::ui_font),
            semi: Font::parse(INTER_SEMI),
            title: Font::parse(SERIF),
            mono: Font::parse(MONO),
            typewriter: Font::parse(TYPEWRITER),
            comic: Font::parse(COMIC),
            script: Font::parse(SCRIPT),
            hyper: haiku_gui::fonts_test::ui_font(),
            cifre: Font::parse(CIFRE),
            ..Self::empty()
        }
    }

    /// Solo il carattere dell'interfaccia: gli effetti dentro gli altri programmi, dove ogni file pesa.
    pub fn interfaccia() -> Fonts {
        Fonts { ui: Font::parse(INTER), semi: Font::parse(INTER_SEMI), ..Self::empty() }
    }

    /// Senza caratteri: tiene il posto di quelli veri mentre la scrivania disegna.
    pub const fn empty() -> Fonts {
        Fonts { ui: None, semi: None, title: None, mono: None, typewriter: None, comic: None, script: None, hyper: None, cifre: None, cassa: Cassa { dove: Vec::new(), v: Vec::new() }, celle: None }
    }

    fn font(&self, f: Face) -> Option<&Font> {
        match f {
            Face::Ui => self.ui.as_ref(),
            Face::Title => self.title.as_ref().or(self.ui.as_ref()),
            Face::Mono => self.mono.as_ref().or(self.ui.as_ref()),
            Face::Typewriter => self.typewriter.as_ref().or(self.ui.as_ref()),
            Face::Comic => self.comic.as_ref().or(self.ui.as_ref()),
            Face::Script => self.script.as_ref().or(self.ui.as_ref()),
            Face::Hyper => self.hyper.as_ref().or(self.ui.as_ref()),
            Face::Ora => self.cifre.as_ref().or(self.ui.as_ref()),
        }
    }

    /// Il carattere ha un disegno per `ch`? (Caratteri: che cosa contiene.)
    pub fn covers(&self, face: Face, ch: char) -> bool {
        self.font(face).is_some_and(|f| f.glyph_id(ch as u32) != 0)
    }

    /// Glifi in cache (per test e diagnostica).
    pub fn cached(&self) -> usize {
        self.cassa.v.len()
    }

    /// Svuota la cache se cresce troppo (ogni glifo pesa pochi KB).
    pub fn trim(&mut self) {
        if self.cassa.v.len() > 3000 {
            self.cassa = Self::empty().cassa;
        }
    }

    /// Ascendente in pixel per una dimensione `px`.
    pub fn ascent(&self, face: Face, px: i32) -> i32 {
        match self.font(face) {
            Some(f) => px * f.ascender / f.upem,
            None => px * 3 / 4,
        }
    }

    pub fn glyph(&mut self, face: Face, ch: char, px: i32, weight: Weight) -> Option<&Glyph> {
        let px = px.clamp(4, 400);
        let key = ((ch as u64) << 24) | ((px as u64) << 6) | ((weight as u64) << 3) | (face as u64);
        let n = match self.cassa.cerca(key) {
            Ok(n) => n,
            Err(_) => {
                let g = self.render(face, ch, px, weight)?;
                self.cassa.metti(key, g)
            }
        };
        Some(&self.cassa.v[n].1)
    }

    /// Carattere e glifo di `ch`. Frecce e simboli che il carattere non ha (tasti nei menu):
    /// dal monospazio, se li ha; poi sostituzioni comuni.
    fn pick(&self, face: Face, ch: char, weight: Weight) -> Option<(&Font, u16)> {
        let f = match (face, weight) {
            (Face::Ui, Weight::Bold) if self.semi.is_some() => self.semi.as_ref()?,
            _ => self.font(face)?,
        };
        let c = ch as u32;
        if f.glyph_id(c) != 0 {
            return Some((f, f.glyph_id(c)));
        }
        if let Some(m) = self.mono.as_ref().filter(|m| m.glyph_id(c) != 0) {
            return Some((m, m.glyph_id(c)));
        }
        Some((f, f.glyph_id(match ch {
            '’' | '‘' => '\'' as u32,
            '“' | '”' => '"' as u32,
            _ => '?' as u32,
        })))
    }

    /// Il peso è quello vero del carattere (Inter 600): niente ingrossamento sintetico.
    fn vero(&self, face: Face, weight: Weight) -> bool {
        face == Face::Ui && weight == Weight::Bold && self.semi.is_some()
    }

    /// Scala, ingrossamento del grassetto e avanzo in 1/64 di pixel.
    fn advance(f: &Font, gid: u16, px: i32, weight: Weight, vero: bool) -> (f32, f32, i32) {
        let sc = px as f32 / f.upem as f32;
        let embolden = match weight {
            _ if vero => 0.0,
            Weight::Regular => 0.0,
            Weight::Bold => px as f32 / 22.0,
        };
        (sc, embolden, ((f.advance(gid) as f32 * sc + embolden) * 64.0) as i32)
    }

    /// Avanzo di `ch` in 1/64 di pixel come `glyph`, senza disegnarlo.
    pub fn adv64(&self, face: Face, ch: char, px: i32, weight: Weight) -> i32 {
        self.pick(face, ch, weight).map_or(0, |(f, gid)| Self::advance(f, gid, px.clamp(4, 400), weight, self.vero(face, weight)).2)
    }

    fn render(&self, face: Face, ch: char, px: i32, weight: Weight) -> Option<Glyph> {
        let (f, gid) = self.pick(face, ch, weight)?;
        let (sc, embolden, adv64) = Self::advance(f, gid, px, weight, self.vero(face, weight));
        let Some(g) = f.glyph(gid) else {
            return Some(Glyph { mask: Arc::default(), adv64 });
        };
        let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        for p in &g.pts[..g.n] {
            x0 = x0.min(p.x);
            x1 = x1.max(p.x);
            y0 = y0.min(p.y);
            y1 = y1.max(p.y);
        }
        let asc = f.ascender as f32 * sc;
        // Pixel: x = fx*sc, y = asc - fy*sc. La maschera parte da (ox, oy).
        let ox = (x0 as f32 * sc) as i32 - 1;
        let oy = (asc - y1 as f32 * sc) as i32 - 1;
        let w = ((x1 - x0) as f32 * sc) as i32 + 4 + embolden as i32;
        let h = ((y1 - y0) as f32 * sc) as i32 + 4;
        let mut r = Raster::new(w.max(1) as usize, h.max(1) as usize);
        let tp = |x: i32, y: i32| (x as f32 * sc - ox as f32, asc - y as f32 * sc - oy as f32);
        let mut start = 0;
        for c in 0..g.nc {
            let end = g.ends[c];
            if end < start || end >= g.n {
                break;
            }
            let pts = &g.pts[start..=end];
            let n = pts.len();
            // Primo punto sulla curva: se il primo è fuori, si parte dal punto medio.
            let first_on = pts.iter().position(|p| p.on);
            let (sx, sy) = match first_on {
                Some(i) => tp(pts[i].x, pts[i].y),
                None => {
                    let a = tp(pts[0].x, pts[0].y);
                    let b = tp(pts[1 % n].x, pts[1 % n].y);
                    ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0)
                }
            };
            let base = first_on.unwrap_or(0);
            let (mut cx, mut cy) = (sx, sy);
            let mut ctrl: Option<(f32, f32)> = None;
            for k in 1..=n {
                let p = pts[(base + k) % n];
                let q = tp(p.x, p.y);
                if p.on {
                    match ctrl.take() {
                        Some(c) => r.quad(cx, cy, c.0, c.1, q.0, q.1),
                        None => r.line(cx, cy, q.0, q.1),
                    }
                    cx = q.0;
                    cy = q.1;
                } else {
                    if let Some(c) = ctrl {
                        let m = ((c.0 + q.0) / 2.0, (c.1 + q.1) / 2.0);
                        r.quad(cx, cy, c.0, c.1, m.0, m.1);
                        cx = m.0;
                        cy = m.1;
                    }
                    ctrl = Some(q);
                }
            }
            match ctrl {
                Some(c) => r.quad(cx, cy, c.0, c.1, sx, sy),
                None => r.line(cx, cy, sx, sy),
            }
            start = end + 1;
        }
        let mut mask = r.mask(ox, oy);
        if embolden > 0.2 {
            let k = embolden.max(1.0) as usize;
            let frac = if embolden < 1.0 { embolden } else { 1.0 };
            let w = mask.w as usize;
            for row in mask.a.chunks_mut(w) {
                for x in (0..w).rev() {
                    let mut m = row[x] as f32;
                    for d in 1..=k {
                        if x >= d {
                            let v = row[x - d] as f32 * if d == k { frac } else { 1.0 };
                            m = m.max(v);
                        }
                    }
                    row[x] = m as u8;
                }
            }
            mask = Mask::new(mask.ox, mask.oy, mask.w, mask.h, mask.a);
        }
        Some(Glyph { mask: Arc::new(mask), adv64 })
    }

    /// Larghezza in pixel di `s` a `px`.
    pub fn width(&mut self, face: Face, px: i32, weight: Weight, s: &str) -> i32 {
        if self.celle.is_some() {
            return s.chars().count() as i32 * crate::celle::CW;
        }
        let mut w = 0;
        for ch in s.chars() {
            if let Some(g) = self.glyph(face, ch, px, weight) {
                w += g.adv64;
            }
        }
        (w + 32) / 64
    }
}
