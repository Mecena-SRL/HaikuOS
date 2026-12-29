//! Caratteri: quelli del sistema, che il programma trova in `C:\Windows\Fonts`. I nomi di Windows diventano il
//! carattere nostro più vicino. Avanzi in punti interi, come fa GDI: i programmi misurano lettera per lettera.
use crate::raster::{Mask, Raster};
use crate::dwrite::disk;
use crate::sfnt::Data;
use crate::ttf::Font;
use crate::*;
use alloc::sync::Arc;
use alloc::boxed::Box;
use alloc::collections::BTreeMap;

/// File, e il suo grassetto se c'è.
pub const FILES: [(&str, &str); 4] = [("inter.ttf", "interb.ttf"), ("mono.ttf", ""), ("serif.ttf", ""), ("hand.ttf", "")];

/// Wingdings: un carattere di soli segni. I più usati, presi da quello a spaziatura fissa.
const SIGNS: u8 = FILES.len() as u8;
fn sign(c: u32) -> u32 {
    let v = match c & 0xFF {
        0x6C | 0x9F => '●', 0x6E | 0xA7 => '■', 0x6F | 0xA8 => '□', 0x75 => '◆', 0xD8 => '▸', 0xFB => '✗', 0xFC | 0xFE => '✓',
        0xD5 | 0xDF | 0xE7 | 0xEF => '←', 0xE0 | 0xE8 | 0xF0 => '→', 0xE1 | 0xE9 | 0xF1 => '↑', 0xE2 | 0xEA | 0xF2 => '↓', 0xF3 => '↔', 0xF4 => '↕',
        _ => return c,
    };
    v as u32
}

pub struct Glyph {
    pub mask: Mask,
    pub adv: i32,
}

/// Il grassetto fatto da noi: ogni riga allargata di `fat` punti verso destra.
pub fn fatten(m: &mut Mask, fat: f32) {
    if fat <= 0.2 {
        return;
    }
    let k = libm::ceilf(fat) as usize;
    for row in m.a.chunks_mut(m.w.max(1) as usize) {
        for x in (0..row.len()).rev() {
            row[x] = (0..=k.min(x)).map(|d| if d == k { (row[x - d] as f32 * (fat + 1.0 - k as f32).min(1.0)) as u8 } else { row[x - d] }).max().unwrap_or(0);
        }
    }
}

/// Una tabella del file di un carattere.
pub fn slice(d: &'static [u8], tag: &[u8; 4]) -> Option<&'static [u8]> {
    let at = crate::ttf::table(d, tag)?;
    // La lunghezza sta accanto al nome, in cima al file.
    let n = d.get(12..)?.chunks_exact(16).find(|r| r[..4] == *tag)?;
    d.get(at..at.checked_add(u32::from_be_bytes([n[12], n[13], n[14], n[15]]) as usize)?)
}

type P = (f32, f32);
/// I tratti di un disegno, ognuno coi suoi punti (due, e quello che lo piega) passati da `tp`; vero: comincia un giro nuovo.
pub fn walk(o: &crate::ttf::Glyph, tp: impl Fn(i32, i32) -> P, mut f: impl FnMut(bool, P, Option<P>, P)) {
    let mid = |a: P, b: P| ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
    let mut from = 0;
    for &end in &o.ends[..o.nc] {
        if end < from || end >= o.n {
            break;
        }
        let (pts, n) = (&o.pts[from..=end], end + 1 - from);
        let at = |i: usize| (tp(pts[i % n].x, pts[i % n].y), pts[i % n].on);
        let first = (0..n).find(|&i| at(i).1);
        let start = first.map_or_else(|| mid(at(0).0, at(n - 1).0), |i| at(i).0);
        let (mut now, mut ctrl, mut new) = (start, None::<P>, true);
        let (from_i, to_i) = first.map_or((0, n), |i| (i + 1, i + n));
        for (q, on) in (from_i..to_i).map(at).chain([(start, true)]) {
            let to = if on { q } else { ctrl.map_or(now, |c| mid(c, q)) };
            if on || ctrl.is_some() {
                f(core::mem::take(&mut new), now, ctrl, to);
            }
            now = to;
            ctrl = (!on).then_some(q);
        }
        from = end + 1;
    }
}

/// Un carattere scelto (`LOGFONT`), con le sue misure in punti.
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Face {
    pub file: u8,
    pub px: i32,
    pub bold: bool,
    pub italic: bool,
    pub under: bool,
    pub strike: bool,
    pub asc: i32,
    pub desc: i32,
}

type File = Option<Font<'static>>;
/// Una famiglia coi suoi file, coi nomi che hanno dentro.
type Family = (Vec<u16>, Vec<Arc<Data>>);
/// Da qui in su `Face::file` è una famiglia del programma.
pub const OWN: u8 = SIGNS + 1;
fn wide(t: &str) -> Vec<u16> { t.encode_utf16().collect() }
const DIR: &str = "C:\\Windows\\Fonts\\";

#[link(name = "kernel32")]
extern "system" {
    fn CreateFileMappingW(h: usize, s: usize, how: u32, hi: u32, lo: u32, n: usize) -> usize;
    fn MapViewOfFile(h: usize, how: u32, hi: u32, lo: u32, n: usize) -> *const u8;
    fn GetFileSizeEx(h: usize, n: *mut u64) -> i32;
}
/// I byte di un file, guardati dov'è: si legge solo quello che serve. Restano per sempre, il programma usa pochi caratteri.
pub fn look(path: &[u16]) -> Option<&'static [u8]> {
    let p: Vec<u16> = path.iter().copied().chain([0]).collect();
    // SAFETY: percorso finito da zero; la vista è lunga quanto il file e non si toglie più.
    unsafe {
        let (h, mut n) = (CreateFileW(p.as_ptr(), 1 << 31, 1, 0, 3, 0, 0), 0);
        if h == usize::MAX {
            return None;
        }
        GetFileSizeEx(h, &mut n);
        let m = CreateFileMappingW(h, 0, 2, 0, 0, 0);
        let v = if m == 0 { core::ptr::null() } else { MapViewOfFile(m, 4, 0, 0, 0) };
        CloseHandle(m);
        CloseHandle(h);
        (!v.is_null()).then(|| core::slice::from_raw_parts(v, n as usize))
    }
}

pub struct Fonts {
    files: BTreeMap<&'static str, File>,
    glyphs: BTreeMap<u64, Glyph>,
    own: Option<Vec<Family>>,
}

impl Fonts {
    pub const fn new() -> Fonts {
        Fonts { files: BTreeMap::new(), glyphs: BTreeMap::new(), own: None }
    }

    /// I caratteri che ha portato il programma: quelli che la sua installazione ha messo in Windows, poi quelli che aggiunge lui.
    pub fn own(&mut self) -> &mut Vec<Family> {
        if self.own.is_none() {
            self.own = Some(Vec::new());
            let ours = |p: &[u16]| FILES.iter().any(|f| [f.0, f.1].iter().any(|n| wide(n) == files::last(p)));
            // SAFETY: percorso intero.
            unsafe { files::expand(&wide(&alloc::format!("{DIR}*"))) }.iter().filter(|p| !ours(&p.0)).for_each(|p| { self.add(&p.0); });
        }
        self.own.as_mut().unwrap()
    }
    pub fn add(&mut self, path: &[u16]) -> bool {
        let from = disk(path.to_vec());
        if self.own().iter().any(|f| f.1.iter().any(|d| d.from == from)) {
            return true;
        }
        let Some(d) = look(path).and_then(|b| Data::new(b, from, None)) else { return false };
        let (n, v) = (d.name(1).unwrap_or_default(), self.own());
        if n.is_empty() || v.len() >= 255 - OWN as usize {
            return false;
        }
        match v.iter_mut().find(|f| lower(&f.0) == lower(&n)) { Some(f) => f.1.push(Arc::new(d)), None => v.push((n, alloc::vec![Arc::new(d)])) }
        true
    }
    /// Il file del programma più vicino a `f`.
    pub fn near(&mut self, f: &Face) -> Option<Arc<Data>> {
        let v = &self.own().get(f.file.checked_sub(OWN)? as usize)?.1;
        v.iter().min_by_key(|d| ((d.italic != f.italic) as u32 * 1000) + d.weight.abs_diff(if f.bold { 700 } else { 400 })).cloned()
    }

    pub fn file(&mut self, name: &'static str) -> File {
        *self.files.entry(name).or_insert_with(|| look(&wide(&alloc::format!("{DIR}{name}"))).and_then(Font::parse))
    }

    /// Il carattere di `f`, e se il grassetto e l'inclinato sono già i suoi.
    fn font(&mut self, f: &Face) -> Option<(Font<'static>, bool, bool)> {
        if let Some(d) = self.near(f) {
            return Some((d.font, d.weight >= 600, d.italic));
        }
        let (plain, bold) = FILES[f.file as usize % FILES.len()];
        if let Some(b) = f.bold.then(|| self.file(bold)).flatten() {
            return Some((b, true, false));
        }
        self.file(plain).or_else(|| self.file(FILES[0].0)).map(|x| (x, false, false))
    }

    /// Da un nome e un'altezza di Windows: negativa è il corpo, positiva la riga intera, zero quella solita.
    pub fn choose(&mut self, name: &[u16], height: i32, weight: i32, pitch: u8) -> Face {
        let n = String::from_utf16_lossy(name).to_lowercase();
        let any = |l: &[&str]| l.iter().any(|x| n.contains(x));
        let own = self.own().iter().position(|f| String::from_utf16_lossy(&f.0).to_lowercase() == n);
        let file = match () {
            _ if own.is_some() => OWN + own.unwrap_or(0) as u8,
            _ if n == "wingdings" => SIGNS,
            _ if any(&["courier", "consol", "mono", "fixed", "terminal", "lucida c"]) => 1,
            _ if any(&["times", "georgia", "cambria", "garamond", "palatino", "roman", "serif"]) && !any(&["sans"]) => 2,
            _ if any(&["comic", "script", "segoe print"]) => 3,
            _ if n.is_empty() && pitch & 3 == 1 => 1,
            _ if n.is_empty() && pitch >> 4 == 1 => 2,
            _ => 0,
        };
        let mut f = Face { file, bold: weight >= 600, ..Face::default() };
        let Some((t, ..)) = self.font(&f) else {
            return Face { px: 12, asc: 10, desc: 3, ..f };
        };
        let line = t.ascender - t.descender;
        f.px = match height {
            0 => 12,
            h if h < 0 => h.saturating_neg(),
            h => h.saturating_mul(t.upem) / line.max(1),
        }
        .clamp(2, 2000);
        let up = |v: i32| (v * f.px + t.upem - 1) / t.upem.max(1);
        (f.asc, f.desc) = (up(t.ascender), up(-t.descender));
        f
    }

    pub fn glyph(&mut self, f: &Face, c: u32) -> &Glyph {
        let k = c as u64 | (f.px as u64) << 24 | (f.file as u64) << 40 | (f.bold as u64) << 48 | (f.italic as u64) << 49;
        if self.glyphs.len() > 4000 {
            self.glyphs.clear();
        }
        if !self.glyphs.contains_key(&k) {
            let g = self.render(f, c);
            self.glyphs.insert(k, g);
        }
        &self.glyphs[&k]
    }

    pub fn adv(&mut self, f: &Face, c: u32) -> i32 {
        self.glyph(f, c).adv
    }

    fn render(&mut self, f: &Face, c: u32) -> Glyph {
        let none = Glyph { mask: Mask::default(), adv: if c < 32 { 0 } else { f.px / 2 } };
        let Some((mut t, mut real, tilt)) = self.font(f) else { return none };
        let c = if f.file == SIGNS { sign(c) } else { c };
        let own = c & crate::glyph::GID != 0;
        let mut g = if own { c as u16 } else { t.glyph_id(c) };
        // Un segno che il carattere non ha: quello a spaziatura fissa ne ha molti di più.
        if g == 0 && !own {
            if let Some(m) = self.file(FILES[1].0).filter(|m| m.glyph_id(c) != 0) {
                (t, g, real) = (m, m.glyph_id(c), false);
            } else if c == 0xA0 || c == 9 {
                g = t.glyph_id(32);
            } else if c < 32 || c == 0x200B {
                return none;
            }
        }
        let sc = f.px as f32 / t.upem as f32;
        let fat = if f.bold && !real { f.px as f32 / 22.0 } else { 0.0 };
        let adv = libm::roundf(t.advance(g) as f32 * sc + fat) as i32;
        let Some(o) = t.glyph(g).filter(|o| o.n > 0) else { return Glyph { mask: Mask::default(), adv } };
        let slant = if f.italic && !tilt { 0.2 } else { 0.0 };
        let tp = |x: i32, y: i32| (x as f32 * sc + y as f32 * sc * slant, -y as f32 * sc);
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for p in &o.pts[..o.n] {
            let (x, y) = tp(p.x, p.y);
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
        }
        let (ox, oy) = (libm::floorf(x0) as i32 - 1, libm::floorf(y0) as i32 - 1);
        let (w, h) = ((libm::ceilf(x1 + fat) as i32 - ox + 2).clamp(1, 4096), (libm::ceilf(y1) as i32 - oy + 2).clamp(1, 4096));
        let mut r = Raster::new(w as usize, h as usize);
        let at = |p: (f32, f32)| (p.0 - ox as f32, p.1 - oy as f32);
        walk(&o, tp, |_, a, c, b| {
            let (a, b) = (at(a), at(b));
            match c.map(at) { Some(c) => r.quad(a.0, a.1, c.0, c.1, b.0, b.1), None => r.line(a.0, a.1, b.0, b.1) }
        });
        let mut m = r.mask(ox, oy);
        fatten(&mut m, fat);
        Glyph { mask: m, adv }
    }

    /// Una tabella del suo file, o tutto (0).
    pub fn bytes(&mut self, f: &Face, tag: u32) -> Option<&'static [u8]> {
        let d = self.font(f)?.0.d;
        if tag == 0 {
            return Some(d);
        }
        slice(d, &tag.to_le_bytes())
    }

    /// Il numero del disegno di una lettera, 0 se non c'è.
    pub fn index(&mut self, f: &Face, c: u32) -> u16 {
        self.font(f).map_or(0, |t| t.0.glyph_id(c))
    }
    pub fn upem(&mut self, f: &Face) -> i32 {
        self.font(f).map_or(2048, |t| t.0.upem)
    }

    /// Le curve di una lettera come le vuole Windows: per ogni giro una testa (lunghezza, 24, da dove), poi i tratti (1 dritto,
    /// 2 curvo, coi loro punti a 32 bit, 16 dopo la virgola).
    pub fn curves(&mut self, f: &Face, c: u32) -> Vec<u8> {
        let Some((t, _, tilt)) = self.font(f) else { return Vec::new() };
        let g = if c & crate::glyph::GID != 0 { c as u16 } else { t.glyph_id(c) };
        let (sc, slant) = (f.px as f32 / t.upem as f32, if f.italic && !tilt { 0.2 } else { 0.0 });
        let (mut v, mut head) = (Vec::<u8>::new(), 0);
        let Some(o) = t.glyph(g) else { return v };
        walk(&o, |x, y| (x as f32 * sc + y as f32 * sc * slant, y as f32 * sc), |new, a, c, b| {
            let mut put = |p: P| [p.0, p.1].iter().for_each(|n| v.extend(((n * 65536.0) as i32).to_le_bytes()));
            if new {
                put((0.0, 0.0));
                put(a);
                head = v.len() - 16;
                v[head + 4] = 24;
            }
            v.extend([1 + c.is_some() as u8, 0, 1 + c.is_some() as u8, 0]);
            let mut put = |p: P| [p.0, p.1].iter().for_each(|n| v.extend(((n * 65536.0) as i32).to_le_bytes()));
            if let Some(c) = c { put(c) }
            put(b);
            let n = (v.len() - head) as u32;
            v[head..head + 4].copy_from_slice(&n.to_le_bytes());
        });
        v
    }

    /// I giri di una lettera, come punti, con l'origine in (`x`, `y`).
    pub fn lines(&mut self, f: &Face, c: u32, x: i32, y: i32) -> Vec<Vec<(i32, i32)>> {
        let Some((t, _, tilt)) = self.font(f) else { return Vec::new() };
        let g = if c & crate::glyph::GID != 0 { c as u16 } else { t.glyph_id(c) };
        let (sc, slant) = (f.px as f32 / t.upem as f32, if f.italic && !tilt { 0.2 } else { 0.0 });
        let (mut v, Some(o)) = (Vec::<Vec<_>>::new(), t.glyph(g)) else { return Vec::new() };
        walk(&o, |a, b| (x as f32 + a as f32 * sc + b as f32 * sc * slant, y as f32 - b as f32 * sc), |new, a, c, b| {
            let r = |p: P| (libm::roundf(p.0) as i32, libm::roundf(p.1) as i32);
            if new { v.push(Vec::from([r(a)])); }
            let Some(w) = v.last_mut() else { return };
            if let Some(c) = c {
                (1..6).map(|i| i as f32 / 6.0).for_each(|t| { let f = |a, c, b| (1.0 - t) * (1.0 - t) * a + 2.0 * t * (1.0 - t) * c + t * t * b; w.push(r((f(a.0, c.0, b.0), f(a.1, c.1, b.1)))) });
            }
            w.push(r(b));
        });
        v
    }

    /// Media delle larghezze delle lettere: la misura delle finestre di dialogo.
    pub fn average(&mut self, f: &Face) -> i32 {
        let s: i32 = (b'A'..=b'Z').chain(b'a'..=b'z').map(|c| self.adv(f, c as u32)).sum();
        (s / 26 + 1) / 2
    }
}
