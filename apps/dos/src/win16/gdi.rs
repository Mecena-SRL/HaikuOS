//! GDI: superfici a 8 bit (RGB 3-3-2), contesti, penne, pennelli, immagini e testo col carattere 8×16.
use super::*;
use res::BITMAP;

const FONT: &[u8; 4096] = include_bytes!("../font.bin");

/// Larghezza e altezza di una lettera, e stile.
pub(crate) type Face = (i32, i32, u8);
pub(crate) const FIXED: u8 = 1;
const BOLD: u8 = 2;
const ITALIC: u8 = 4;
const UNDERLINE: u8 = 8;
pub(crate) const SYSTEM: Face = (8, 16, 0);

/// Colonne vuote a sinistra e colonne scritte di una lettera.
fn ink(ch: u8) -> (i32, i32) {
    let bits = FONT[ch as usize * 16..][..16].iter().fold(0, |a, &b| a | b);
    if bits == 0 { (0, 0) } else { (bits.leading_zeros() as i32, 8 - (bits.leading_zeros() + bits.trailing_zeros()) as i32) }
}
/// Cifre e cornici restano larghe uguali, così le colonne non si scompongono.
fn mono(ch: u8, style: u8) -> bool { style & FIXED != 0 || (0xb0..0xe0).contains(&ch) || ch.is_ascii_digit() }
fn lead(ch: u8, style: u8) -> i32 { if mono(ch, style) { 0 } else { ink(ch).0 } }
/// Di quanti punti avanza il testo dopo una lettera.
fn advance(ch: u8, (w, _, style): Face) -> i32 {
    let units = match ink(ch).1 { _ if mono(ch, style) => if ch.is_ascii_digit() && style & FIXED == 0 { 7 } else { 8 }, 0 => 4, n => n + 1 };
    (units * w / 8).max(1) + (style & BOLD != 0) as i32
}
pub(crate) fn width(s: &[u8], font: Face) -> i32 { s.iter().map(|&c| advance(c, font)).sum() }

/// Il testo a righe larghe al più `room` punti: si va a capo tra le parole, e dentro solo se non c'è altro.
pub(crate) fn wrap(text: &[u8], room: i32, font: Face) -> Vec<Vec<u8>> {
    let mut lines: Vec<Vec<u8>> = Vec::new();
    for part in text.split(|&c| c == b'\n') {
        let mut line = Vec::new();
        for word in part.split(|&c| c == b' ') {
            if !line.is_empty() && width(&line, font) + width(b" ", font) + width(word, font) > room { lines.push(core::mem::take(&mut line)); }
            if !line.is_empty() { line.push(b' '); }
            for &c in word {
                if !line.is_empty() && width(&line, font) + advance(c, font) > room { lines.push(core::mem::take(&mut line)); }
                line.push(c);
            }
        }
        lines.push(line);
    }
    lines
}
pub(crate) const BLACK: u8 = 0;
pub(crate) const WHITE: u8 = 0xff;
pub(crate) const GREY: u8 = 0x92;
pub(crate) const SILVER: u8 = 0xb6;
pub(crate) const BLUE: u8 = 0x02;

/// I colori di serie di Windows a metà intensità: posto nella tavolozza e valore esatto (`COLORREF`).
const HALF: [(u8, u32); 8] = [(0x80, 0x000080), (0x10, 0x008000), (0x90, 0x008080), (BLUE, 0x800000),
    (0x82, 0x800080), (0x12, 0x808000), (GREY, 0x808080), (SILVER, 0xc0c0c0)];
/// I 256 colori: tre bit di rosso, tre di verde, due di blu, più quelli di serie giusti.
pub(crate) fn palette() -> [[u8; 3]; 256] {
    let mut p: [[u8; 3]; 256] = core::array::from_fn(|i| [(i >> 5) * 63 / 7, (i >> 2 & 7) * 63 / 7, (i & 3) * 21].map(|v| v as u8));
    for (i, c) in HALF { p[i as usize] = [c, c >> 8, c >> 16].map(|v| (v as u8) >> 2); }
    p
}
/// Il colore più vicino a un `COLORREF` (0x00BBGGRR).
pub(crate) fn colour(c: u32) -> u8 {
    let (r, g, b) = (c as u8, (c >> 8) as u8, (c >> 16) as u8);
    if r == g && g == b {
        match r { 0xa0..=0xd8 => return SILVER, 0x60..=0x9f => return GREY, _ => {} }
    }
    (r & 0xe0) | (g >> 3 & 0x1c) | b >> 6
}
fn colorref(c: u8) -> u32 {
    // Chi rilegge un punto lo confronta col colore che ha chiesto.
    if let Some(h) = HALF.iter().find(|h| h.0 == c) { return h.1; }
    let p = palette()[c as usize];
    let v = p.map(|v| (v as u32) << 2 | v as u32 >> 4);
    v[0] | v[1] << 8 | v[2] << 16
}

/// Un rettangolo di punti. Le funzioni di disegno vogliono sinistra, alto, destra, basso (gli ultimi fuori).
#[derive(Default, Clone)]
pub(crate) struct Surf { pub w: i32, pub h: i32, pub px: Vec<u8> }

impl Surf {
    pub fn new(w: i32, h: i32, c: u8) -> Surf {
        let (w, h) = (w.clamp(0, 2048), h.clamp(0, 2048));
        Surf { w, h, px: alloc::vec![c; (w * h) as usize] }
    }
    pub fn get(&self, x: i32, y: i32) -> Option<u8> {
        (x >= 0 && y >= 0 && x < self.w && y < self.h).then(|| self.px[(y * self.w + x) as usize])
    }
    pub fn dot(&mut self, x: i32, y: i32, c: u8) {
        if x >= 0 && y >= 0 && x < self.w && y < self.h { self.px[(y * self.w + x) as usize] = c; }
    }
    pub fn fill(&mut self, [l, t, r, b]: [i32; 4], c: u8) {
        let (l, r) = (l.clamp(0, self.w), r.clamp(0, self.w));
        for y in t.clamp(0, self.h)..b.clamp(0, self.h) {
            if l < r { self.px[(y * self.w + l) as usize..(y * self.w + r) as usize].fill(c); }
        }
    }
    pub fn frame(&mut self, [l, t, r, b]: [i32; 4], c: u8) {
        self.fill([l, t, r, t + 1], c);
        self.fill([l, b - 1, r, b], c);
        self.fill([l, t, l + 1, b], c);
        self.fill([r - 1, t, r, b], c);
    }
    pub fn line(&mut self, a: (i32, i32), b: (i32, i32), c: u8, width: i32) {
        for (x, y) in points(a, b) {
            self.fill([x - width / 2, y - width / 2, x - width / 2 + width.max(1), y - width / 2 + width.max(1)], c);
        }
    }
    /// Testo col carattere di sistema, proporzionale; `bg` riempie il fondo.
    pub fn text(&mut self, x: i32, y: i32, s: &[u8], c: u8, bg: Option<u8>) { self.text_sized(x, y, s, c, bg, SYSTEM) }
    pub fn text_sized(&mut self, mut x: i32, y: i32, s: &[u8], c: u8, bg: Option<u8>, font: Face) {
        let (w, h, style) = font;
        for &ch in s {
            if x >= self.w { break; }
            let (lead, next) = (lead(ch, style), advance(ch, font));
            if let Some(bg) = bg { self.fill([x, y, x + next, y + h], bg); }
            for row in 0..16 {
                let lean = if style & ITALIC != 0 { (12 - row) / 4 } else { 0 };
                for col in lead..8 {
                    // Un punto acceso resta almeno largo uno, anche quando si stringe.
                    if FONT[ch as usize * 16 + row as usize] >> (7 - col) & 1 != 0 {
                        let (col, px, py) = (col - lead, x + lean + (col - lead) * w / 8, y + row * h / 16);
                        let right = (x + lean + (col + 1) * w / 8).max(px + 1) + (style & BOLD != 0) as i32;
                        self.fill([px, py, right, (y + (row + 1) * h / 16).max(py + 1)], c);
                    }
                }
            }
            x += next;
        }
        if style & UNDERLINE != 0 { let end = x; self.fill([end - width(s, font), y + h - 2, end, y + h - 1], c); }
    }
    /// Copia `from` in (x, y).
    pub fn put(&mut self, from: &Surf, x: i32, y: i32) {
        let (a, b) = ((-x).max(0), (self.w - x).min(from.w));
        for row in (-y).max(0)..(self.h - y).min(from.h) {
            if a >= b { break; }
            let at = ((y + row) * self.w + x + a) as usize;
            self.px[at..at + (b - a) as usize].copy_from_slice(&from.px[(row * from.w + a) as usize..(row * from.w + b) as usize]);
        }
    }
}

/// I punti di un segmento, dal primo al penultimo (come `LineTo`) più l'ultimo.
pub(crate) fn points((mut x, mut y): (i32, i32), (x1, y1): (i32, i32)) -> impl Iterator<Item = (i32, i32)> {
    let (dx, dy) = ((x1 - x).abs(), -(y1 - y).abs());
    let (sx, sy) = ((x1 - x).signum(), (y1 - y).signum());
    let (mut err, mut done) = (dx + dy, false);
    core::iter::from_fn(move || {
        if done { return None; }
        let p = (x, y);
        done = x == x1 && y == y1;
        let e = 2 * err;
        if e >= dy { err += dy; x += sx; }
        if e <= dx { err += dx; y += sy; }
        Some(p)
    }).take(4096)
}

pub(crate) enum Obj {
    /// Stile (5: nessuna), spessore, colore.
    Pen(u16, i32, u8),
    Brush(Option<u8>),
    Font(Face),
    Palette,
    /// Immagine; `true` se a un bit (0 nero, 255 bianco).
    Bitmap(Surf, bool),
}

/// Un contesto di disegno: su una finestra o su un'immagine in memoria.
#[derive(Clone, Default)]
pub(crate) struct Dc {
    pub win: u16,
    pub bmp: u16,
    pen: u16,
    brush: u16,
    font: u16,
    text: u8,
    back: u8,
    transparent: bool,
    rop2: u16,
    at: (i32, i32),
}

/// Le maniglie: 0x100+n oggetti di serie, 0x200+n creati, 0x4000+n contesti.
const STOCK: u16 = 0x100;
const OBJ: u16 = 0x200;
const DC: u16 = 0x4000;

impl Pc {
    pub(crate) fn new_obj(&mut self, o: Obj) -> u16 {
        let i = self.win.objs.iter().position(Option::is_none).unwrap_or(self.win.objs.len());
        if i >= 0x3000 { return 0; }
        if i == self.win.objs.len() { self.win.objs.push(None); }
        self.win.objs[i] = Some(o);
        OBJ + i as u16
    }
    pub(crate) fn obj(&self, h: u16) -> Option<&Obj> { self.win.objs.get(h.checked_sub(OBJ)? as usize)?.as_ref() }
    pub(crate) fn set_bitmap(&mut self, h: u16, s: Surf, mono: bool) {
        if let Some(Some(o @ Obj::Bitmap(..))) = h.checked_sub(OBJ).and_then(|i| self.win.objs.get_mut(i as usize)) { *o = Obj::Bitmap(s, mono); }
    }
    fn delete_obj(&mut self, h: u16) {
        if let Some(o) = h.checked_sub(OBJ).and_then(|i| self.win.objs.get_mut(i as usize)) { *o = None; }
    }
    pub(crate) fn brush(&self, h: u16) -> Option<u8> {
        match h {
            // WHITE, LTGRAY, GRAY, DKGRAY, BLACK, NULL.
            0x100 => Some(WHITE),
            0x101 => Some(SILVER),
            0x102 | 0x103 => Some(GREY),
            0x104 => Some(BLACK),
            0x105 => None,
            // COLOR_qualcosa + 1, nelle classi.
            16 => Some(SILVER),
            1..=31 => Some(WHITE),
            _ => match self.obj(h) { Some(Obj::Brush(c)) => *c, _ => None },
        }
    }
    fn pen(&self, h: u16) -> Option<(i32, u8)> {
        match h {
            0x106 => Some((1, WHITE)),
            0x108 => None,
            _ => match self.obj(h) { Some(Obj::Pen(s, w, c)) => (*s != 5).then_some((*w, *c)), _ => Some((1, BLACK)) },
        }
    }
    pub(crate) fn new_dc(&mut self, win: u16, bmp: u16) -> u16 {
        let dc = Dc { win, bmp, pen: STOCK + 7, brush: STOCK, back: WHITE, rop2: 13, ..Dc::default() };
        let i = self.win.dcs.iter().position(Option::is_none).unwrap_or(self.win.dcs.len());
        if i >= 0x1000 { return 0; }
        if i == self.win.dcs.len() { self.win.dcs.push(None); }
        self.win.dcs[i] = Some(dc);
        DC + i as u16
    }
    pub(crate) fn dc(&mut self, h: u16) -> Option<&mut Dc> { self.win.dcs.get_mut(h.checked_sub(DC)? as usize)?.as_mut() }
    pub(crate) fn free_dc(&mut self, h: u16) {
        if let Some(d) = h.checked_sub(DC).and_then(|i| self.win.dcs.get_mut(i as usize)) { *d = None; }
    }
    /// La superficie su cui disegna il contesto, e se è a un bit.
    fn surface(&mut self, dc: &Dc) -> Option<(&mut Surf, bool)> {
        if dc.win != 0 {
            self.win.dirty = true;
            return self.window(dc.win).map(|w| (&mut w.surf, false));
        }
        match self.win.objs.get_mut(dc.bmp.checked_sub(OBJ)? as usize)?.as_mut()? {
            Obj::Bitmap(s, mono) => Some((s, *mono)),
            _ => None,
        }
    }
    fn paint(&mut self, h: u16, f: impl FnOnce(&mut Surf, &Dc)) {
        let Some(dc) = self.dc(h).map(|d| d.clone()) else { return };
        if let Some((s, _)) = self.surface(&dc) { f(s, &dc); }
    }

    pub(crate) fn fill_rect(&mut self, h: u16, r: [i32; 4], brush: u16) {
        if let Some(c) = self.brush(brush) { self.paint(h, |s, _| s.fill(r, c)); }
    }

    /// Copia un rettangolo da un contesto all'altro, allungandolo se serve, con l'operazione sui bit di `rop`.
    fn blit(&mut self, to: u16, [x, y, w, h]: [i32; 4], from: u16, [sx, sy, sw, sh]: [i32; 4], rop: u32) {
        let Some(dst) = self.dc(to).map(|d| d.clone()) else { return };
        let brush = self.brush(dst.brush).unwrap_or(WHITE);
        // La sorgente si copia prima: può essere la stessa superficie.
        let src = self.dc(from).map(|d| d.clone()).and_then(|d| {
            let (text, back) = (d.back, d.text);
            self.surface(&d).map(|(s, mono)| (s.clone(), mono, text, back))
        });
        let Some((s, mono)) = self.surface(&dst) else { return };
        let (rop, w, h) = ((rop >> 16) as u8, w.clamp(-2048, 2048), h.clamp(-2048, 2048));
        for row in 0..h {
            for col in 0..w {
                let v = src.as_ref().map_or(0, |(b, from_mono, src_back, _)| {
                    let v = b.get(sx + col * sw / w.max(1), sy + row * sh / h.max(1)).unwrap_or(0);
                    match (from_mono, mono) {
                        (true, false) => if v == 0 { dst.text } else { dst.back },
                        (false, true) => if v == *src_back { WHITE } else { BLACK },
                        _ => v,
                    }
                });
                let Some(d) = s.get(x + col, y + row) else { continue };
                // Il codice dell'operazione è la sua tavola di verità su pennello, sorgente e destinazione.
                let mut out = 0;
                for i in 0..8 {
                    if rop >> i & 1 != 0 {
                        let pick = |bit: u8, v: u8| if i & bit != 0 { v } else { !v };
                        out |= pick(4, brush) & pick(2, v) & pick(1, d);
                    }
                }
                s.dot(x + col, y + row, out);
            }
        }
    }

    /// Un'immagine da un DIB: intestazione, tavolozza e punti dal basso.
    pub(crate) fn dib(header: &[u8], bits: Option<&[u8]>, height: Option<i32>) -> Option<(Surf, bool)> {
        let d = |i: usize| header.get(i..i + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap_or_default()));
        let word = |i: usize| header.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
        let size = d(0)? as usize;
        let (w, h, bpp, entry) = if size == 12 {
            (word(4)? as i32, word(6)? as i32, word(10)?, 3)
        } else {
            if d(16)? != 0 { return None; }
            (d(4)? as i32, d(8)? as i32, word(14)?, 4)
        };
        let h = height.unwrap_or(h.abs());
        if !(1..=2048).contains(&w) || !(1..=2048).contains(&h) || !matches!(bpp, 1 | 4 | 8 | 24) { return None; }
        let used = if size >= 40 { d(32)? as usize } else { 0 };
        let colours = if bpp == 24 { 0 } else if used != 0 { used.min(256) } else { 1 << bpp };
        let pal: Vec<u8> = (0..colours).map(|i| {
            let at = size + i * entry;
            header.get(at..at + 3).map_or(0, |c| colour(c[2] as u32 | (c[1] as u32) << 8 | (c[0] as u32) << 16))
        }).collect();
        let bits = match bits { Some(b) => b, None => header.get(size + colours * entry..)? };
        let stride = (w as usize * bpp as usize).div_ceil(32) * 4;
        let mut s = Surf::new(w, h, 0);
        for y in 0..h {
            let row = bits.get((h - 1 - y) as usize * stride..)?.get(..stride)?;
            for x in 0..w {
                let x_ = x as usize;
                let c = match bpp {
                    24 => colour(row[x_ * 3 + 2] as u32 | (row[x_ * 3 + 1] as u32) << 8 | (row[x_ * 3] as u32) << 16),
                    b => {
                        let v = row[x_ * b as usize / 8] >> (8 - b as usize - x_ * b as usize % 8) & ((1u16 << b) - 1) as u8;
                        pal.get(v as usize).copied().unwrap_or(0)
                    }
                };
                s.dot(x, y, c);
            }
        }
        let mono = bpp == 1 && pal.iter().all(|&c| c == BLACK || c == WHITE);
        Some((s, mono))
    }
    /// Un'immagine da un `BITMAP` del programma: righe allineate alla parola, dall'alto.
    fn bitmap_from(&mut self, w: i32, h: i32, bpp: u16, bits: u32) -> u16 {
        let (w, h) = (w.clamp(1, 2048), h.clamp(1, 2048));
        let mono = bpp == 1;
        let mut s = Surf::new(w, h, 0);
        if bits >> 16 != 0 {
            let at = self.far(bits);
            let stride = (w as u32 * bpp.clamp(1, 8) as u32).div_ceil(16) * 2;
            for y in 0..h {
                for x in 0..w {
                    let v = if mono {
                        if self.hw.read(at + y as u32 * stride + x as u32 / 8) >> (7 - x % 8) & 1 != 0 { WHITE } else { BLACK }
                    } else { self.hw.read(at + y as u32 * stride + x as u32) };
                    s.dot(x, y, v);
                }
            }
        }
        self.new_obj(Obj::Bitmap(s, mono))
    }
    pub(crate) fn load_bitmap(&mut self, name: u32) -> u16 {
        let Some((s, mono)) = self.resource(BITMAP, name).and_then(|d| Pc::dib(&d, None, None)) else { return 0 };
        self.new_obj(Obj::Bitmap(s, mono))
    }

    fn font(&mut self, h: u16) -> Face {
        let font = self.dc(h).map_or(0, |d| d.font);
        // OEM, ANSI e SYSTEM a passo fisso.
        if [10, 11, 16].iter().any(|&k| font == STOCK + k) { return (8, 16, FIXED); }
        match self.obj(font) { Some(&Obj::Font(f)) => f, _ => SYSTEM }
    }
    /// `CreateFont`: altezza (negativa: senza gli spazi), larghezza (0: come viene), peso, stile e passo.
    pub(crate) fn new_font(&mut self, tall: i32, wide: i32, weight: i32, italic: bool, underline: bool, pitch: u8) -> u16 {
        let tall = if tall == 0 { 16 } else { tall.saturating_abs().clamp(6, 96) };
        let wide = if wide == 0 { (tall / 2).max(5) } else { wide.saturating_abs().clamp(4, 48) };
        // FIXED_PITCH o FF_MODERN.
        let style = if pitch & 3 == 1 || pitch & 0xf0 == 0x30 { FIXED } else { 0 } | if weight >= 600 { BOLD } else { 0 }
            | if italic { ITALIC } else { 0 } | if underline { UNDERLINE } else { 0 };
        self.new_obj(Obj::Font((wide, tall, style)))
    }
    fn text_out(&mut self, h: u16, x: i32, y: i32, s: &[u8]) {
        let size = self.font(h);
        self.paint(h, |surf, dc| surf.text_sized(x, y, s, dc.text, (!dc.transparent).then_some(dc.back), size));
    }

    /// `DrawText`: a capo, allineamento e solo misura.
    pub(crate) fn draw_text(&mut self, h: u16, text: &[u8], rect: u32, flags: u16) -> u32 {
        let [l, t, r, b] = self.rect(rect);
        let font = self.font(h);
        let ch = font.1;
        let room = if flags & 0x10 != 0 { (r - l).max(font.0) } else { i32::MAX };
        let clean: Vec<u8> = text.iter().map(|&c| if c == b'\n' && flags & 0x20 != 0 { b' ' } else { c })
            .filter(|&c| c != b'\r' && (c != b'&' || flags & 0x800 != 0)).collect();
        let lines = wrap(&clean, room, font);
        let (wide, high) = (lines.iter().map(|l| width(l, font)).max().unwrap_or(0), lines.len() as i32 * ch);
        if flags & 0x400 != 0 {
            self.put_words(rect, &[l, t, if flags & 0x10 != 0 { r } else { l + wide }, t + high]);
            return high as u32;
        }
        let mut y = match () { _ if flags & 0x24 == 0x24 => t + (b - t - ch) / 2, _ if flags & 0x28 == 0x28 => b - ch, _ => t };
        for line in &lines {
            let n = width(line, font);
            let x = if flags & 1 != 0 { l + (r - l - n) / 2 } else if flags & 2 != 0 { r - n } else { l };
            self.text_out(h, x, y, line);
            y += ch;
        }
        high as u32
    }

    pub(crate) fn gdi(&mut self, n: u16, a: &Args) -> Out {
        let h = a.w(0);
        Out::Ret(match n {
            // SetBkColor, SetTextColor, SetBkMode, SetROP2, SetMapMode.
            1 => { let c = colour(a.l(1)); self.dc(h).map_or(0, |d| colorref(core::mem::replace(&mut d.back, c))) }
            9 => { let c = colour(a.l(1)); self.dc(h).map_or(0, |d| colorref(core::mem::replace(&mut d.text, c))) }
            2 => { if let Some(d) = self.dc(h) { d.transparent = a.w(1) == 1; } 2 }
            4 => self.dc(h).map_or(0, |d| core::mem::replace(&mut d.rop2, a.w(1)) as u32),
            3 => 1,
            // LineTo, MoveTo, MoveToEx.
            19 => {
                let to = (a.s(1), a.s(2));
                let Some((pen, rop, from)) = self.dc(h).map(|d| (d.pen, d.rop2, core::mem::replace(&mut d.at, to))) else { return Out::Ret(0) };
                if let Some((w, c)) = self.pen(pen) {
                    self.paint(h, |s, _| if rop == 6 {
                        for (x, y) in points(from, to) { if let Some(v) = s.get(x, y) { s.dot(x, y, !v); } }
                    } else { s.line(from, to, c, w) });
                }
                1
            }
            20 => { let to = (a.s(1), a.s(2)); self.dc(h).map_or(0, |d| { let o = core::mem::replace(&mut d.at, to); o.0 as u16 as u32 | (o.1 as u32) << 16 }) }
            483 => {
                let to = (a.s(1), a.s(2));
                let old = self.dc(h).map_or((0, 0), |d| core::mem::replace(&mut d.at, to));
                if a.l(3) >> 16 != 0 { self.put_words(a.l(3), &[old.0, old.1]); }
                1
            }
            // Rectangle.
            27 => {
                let r = [a.s(1), a.s(2), a.s(3), a.s(4)];
                let Some(dc) = self.dc(h).map(|d| d.clone()) else { return Out::Ret(0) };
                let (brush, pen) = (self.brush(dc.brush), self.pen(dc.pen));
                self.paint(h, |s, _| {
                    if let Some(c) = brush { s.fill(r, c); }
                    if let Some((_, c)) = pen { s.frame(r, c); }
                });
                1
            }
            // PatBlt, BitBlt, StretchBlt.
            29 => { let r = [a.s(1), a.s(2), a.s(3), a.s(4)]; self.blit(h, r, 0, [0; 4], a.l(5)); 1 }
            34 => { let (w, hh) = (a.s(3), a.s(4)); self.blit(h, [a.s(1), a.s(2), w, hh], a.w(5), [a.s(6), a.s(7), w, hh], a.l(8)); 1 }
            35 => { self.blit(h, [a.s(1), a.s(2), a.s(3), a.s(4)], a.w(5), [a.s(6), a.s(7), a.s(8), a.s(9)], a.l(10)); 1 }
            33 => {
                let at = self.far(a.l(3));
                let text: Vec<u8> = (0..a.w(4).min(512) as u32).map(|i| self.hw.read(at + i)).collect();
                self.text_out(h, a.s(1), a.s(2), &text);
                1
            }
            45 => {
                let o = a.w(1);
                let kind = match (o, self.obj(o)) {
                    (0x100..=0x105, _) | (_, Some(Obj::Brush(_))) => 0,
                    (0x106..=0x108, _) | (_, Some(Obj::Pen(..))) => 1,
                    (0x10a..=0x110, _) => 3,
                    (_, Some(Obj::Bitmap(..))) => 2,
                    (_, Some(Obj::Font(..))) => 3,
                    _ => return Out::Ret(STOCK as u32 + 13),
                };
                let Some(d) = self.dc(h) else { return Out::Ret(0) };
                let slot = match kind { 0 => &mut d.brush, 1 => &mut d.pen, 2 => &mut d.bmp, _ => &mut d.font };
                core::mem::replace(slot, o) as u32
            }
            // CreateBitmap e CreateBitmapIndirect.
            48 => self.bitmap_from(a.s(0), a.s(1), a.w(3), a.l(4)) as u32,
            49 => {
                let at = self.far(a.l(0));
                let (w, hh, bpp, bits) = (self.peek(at + 2, 2), self.peek(at + 4, 2), self.peek(at + 9, 1), self.peek(at + 10, 4));
                self.bitmap_from(w as i32, hh as i32, bpp as u16, bits) as u32
            }
            // Da un contesto in memoria senza immagine nasce un'immagine a un bit.
            51 => {
                let mono = self.dc(h).map(|d| d.clone()).is_some_and(|d| d.win == 0 && self.surface(&d).is_none_or(|s| s.1));
                self.new_obj(Obj::Bitmap(Surf::new(a.s(1).max(1), a.s(2).max(1), 0), mono)) as u32
            }
            52 => {
                let one = self.new_obj(Obj::Bitmap(Surf::new(1, 1, 0), true));
                self.new_dc(0, one) as u32
            }
            // CreateFontIndirect.
            57 => {
                let at = self.far(a.l(0));
                let (tall, wide, weight) = (self.peek(at, 2) as i16 as i32, self.peek(at + 2, 2) as i16 as i32, self.peek(at + 8, 2) as i32);
                let [italic, underline, pitch] = [10, 11, 17].map(|k| self.peek(at + k, 1) as u8);
                self.new_font(tall, wide, weight, italic != 0, underline != 0, pitch) as u32
            }
            61 => { let c = colour(a.l(2)); self.new_obj(Obj::Pen(a.w(0), a.s(1).clamp(1, 32), c)) as u32 }
            66 => { let c = colour(a.l(0)); self.new_obj(Obj::Brush(Some(c))) as u32 }
            67 => 1,
            68 => { self.free_dc(h); 1 }
            69 => { self.delete_obj(h); 1 }
            // GetDeviceCaps.
            80 => match a.w(1) { 8 => 640, 10 => 480, 12 => 8, 14 => 1, 24 => 256, 88 | 90 => 96, _ => 0 },
            81 => 1,
            // GetObject: solo il `BITMAP`.
            82 => match self.obj(h) {
                Some(Obj::Bitmap(s, mono)) if a.w(1) >= 14 => {
                    let (w, hh, bpp) = (s.w, s.h, if *mono { 1 } else { 8 });
                    self.put_words(a.l(2), &[0, w, hh, (w * bpp + 15) / 16 * 2, 1 | bpp << 8, 0, 0]);
                    14
                }
                _ => 0,
            },
            83 => {
                let Some(dc) = self.dc(h).map(|d| d.clone()) else { return Out::Ret(u32::MAX) };
                self.surface(&dc).and_then(|(s, _)| s.get(a.s(1), a.s(2))).map_or(u32::MAX, colorref)
            }
            87 => STOCK as u32 + h as u32,
            // GetTextExtent e GetTextExtentPoint.
            91 => {
                let (at, f) = (self.far(a.l(1)), self.font(h));
                let text: Vec<u8> = (0..a.w(2).min(512) as u32).map(|i| self.hw.read(at + i)).collect();
                (f.1 as u32) << 16 | width(&text, f) as u32 & 0xffff
            }
            471 => {
                let (at, f) = (self.far(a.l(1)), self.font(h));
                let text: Vec<u8> = (0..a.w(2).min(512) as u32).map(|i| self.hw.read(at + i)).collect();
                self.put_words(a.l(3), &[width(&text, f), f.1]);
                1
            }
            // GetTextMetrics: altezza, salita, discesa, interlinee, larghezze, peso.
            93 => {
                let at = self.far(a.l(1));
                for k in 0..31 { self.poke(at + k, 1, 0); }
                let (w, t, style) = self.font(h);
                let w = if style & FIXED != 0 { w } else { w * 7 / 8 };
                for (k, v) in [(0, t), (2, t - t / 4), (4, t / 4), (10, w), (12, w), (14, 400)] { self.poke(at + k, 2, v as u32); }
                1
            }
            // LineDDA: una chiamata al programma per ogni punto.
            100 => {
                let proc = ((a.l(4) >> 16) as u16, a.l(4) as u16);
                let data = a.l(5);
                let steps = points((a.s(0), a.s(1)), (a.s(2), a.s(3)))
                    .map(|(x, y)| Step::Call(proc, alloc::vec![x as u16, y as u16, (data >> 16) as u16, data as u16])).collect();
                return Out::Do(steps, Some(1));
            }
            153 => self.new_dc(0, 0) as u32,
            // CreatePalette: i colori sono quelli che sono.
            360 => self.new_obj(Obj::Palette) as u32,
            // CreateDIBitmap(dc, intestazione, uso, punti, info, colori).
            442 => {
                if a.l(2) & 4 == 0 { return Out::Ret(self.new_obj(Obj::Bitmap(Surf::new(1, 1, 0), false)) as u32); }
                let (info, bits) = (self.far(a.l(4)), self.far(a.l(3)));
                let header: Vec<u8> = (0..40 + 1024).map(|i| self.hw.read(info + i)).collect();
                let head = Pc::dib(&header, Some(&[0; 4]), Some(1));
                let w = head.map_or(2048, |s| s.0.w) as u32;
                let tall = u32::from_le_bytes([header[8], header[9], header[10], header[11]]).min(2048);
                let data: Vec<u8> = (0..(w * 3 + 3) / 4 * 4 * tall).map(|i| self.hw.read(bits + i)).collect();
                match Pc::dib(&header, Some(&data), None) { Some((s, m)) => self.new_obj(Obj::Bitmap(s, m)) as u32, None => 0 }
            }
            _ => 0,
        })
    }

}
