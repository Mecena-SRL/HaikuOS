//! `gdi32`: contesti di disegno (`HDC`), penne, pennelli, immagini, zone, e le funzioni che disegnano figure.
use crate::draw::*;
use crate::font::Face;
use crate::raster::Seg;
use crate::*;
use alloc::rc::Rc;
use alloc::vec;

pub enum Gdi {
    /// Stile (`PS_…`), spessore, colore.
    Pen(u32, i32, u32),
    Brush(Ink),
    /// Il carattere, e il `LOGFONTW` da cui viene.
    Font(Face, [u8; 92]),
    Bitmap(Bitmap),
    Region(Region),
    /// I colori come li scrive Windows (`PALETTEENTRY`).
    Palette(Vec<u32>),
}

#[link(name = "kernel32")]
extern "system" {
    fn MapViewOfFile(h: usize, how: u32, hi: u32, lo: u32, n: usize) -> *mut u8;
    fn UnmapViewOfFile(p: *const u8) -> i32;
}
/// Memoria in comune, finché serve.
struct View(*const u8);
impl Drop for View {
    fn drop(&mut self) {
        // SAFETY: l'ha data `MapViewOfFile` in `CreateDIBSection`.
        unsafe { UnmapViewOfFile(self.0) };
    }
}

/// Punti di un'immagine. `bits` è di `_own`, della memoria del programma, o di `_view` (`CreateDIBSection` con un file).
pub struct Bitmap {
    pub w: i32,
    pub h: i32,
    pub bpp: u32,
    step: isize,
    pub bits: *mut u8,
    _own: Vec<u128>,
    _view: Option<View>,
    /// La prima riga in memoria è quella in basso.
    up: bool,
    dib: bool,
    pal: Vec<u32>,
}

impl Bitmap {
    pub fn bytes(&self) -> usize {
        (self.step.unsigned_abs() as i64 * self.h as i64) as usize
    }
    /// Righe lunghe multipli di 4 byte. `None` se è troppo grande.
    pub fn new(w: i32, h: i32, bpp: u32, up: bool, dib: bool) -> Option<Bitmap> {
        let bpp = match bpp { 1 | 4 | 8 | 16 | 24 | 32 => bpp, 2 => 4, _ => return None };
        let step = (w.max(1) as i64 * bpp as i64 + 31) / 32 * 4;
        let n = step.checked_mul(h.max(1) as i64).filter(|&n| n <= 1 << 28 && w <= 1 << 15 && h <= 1 << 15)?;
        let mut own = Vec::new();
        own.try_reserve_exact(n as usize / 16 + 1).ok()?;
        own.resize(n as usize / 16 + 1, 0u128);
        let pal = if bpp <= 8 { (0..256).map(|i| if bpp == 1 { i * 0xFF_FFFF & 0xFF_FFFF } else { i * 0x01_0101 }).collect() } else { Vec::new() };
        Some(Bitmap { w: w.max(1), h: h.max(1), bpp, step: step as isize, bits: own.as_mut_ptr() as *mut u8, _own: own, _view: None, up, dib, pal })
    }
    pub fn surf(&self) -> Surf {
        let end = self.step * (self.h - 1) as isize;
        // SAFETY: l'ultima riga è dentro `bits`.
        let px = if self.up { unsafe { self.bits.offset(end) } } else { self.bits };
        Surf { px, w: self.w, h: self.h, step: if self.up { -self.step } else { self.step }, bpp: self.bpp, pal: self.pal.as_ptr(), key: None }
    }
    fn mono(&self) -> bool {
        self.bpp == 1 && !self.dib
    }
}

#[derive(Clone)]
pub struct Attr {
    pub pen: usize,
    pub brush: usize,
    pub font: usize,
    pub fg: u32,
    pub bg: u32,
    pub opaque: bool,
    pub align: u32,
    pub rop: i32,
    pub pos: (i32, i32),
    /// `SelectClipRgn`, in punti del contesto.
    pub clip: Option<Region>,
    pub brush_org: (i32, i32),
    pub stretch: i32,
    pub fill: i32,
    pub extra: i32,
    mode: i32,
    /// Finestra e sua misura, vista e sua misura: come si passa dalle coordinate del programma ai punti.
    pub wo: (i32, i32),
    pub we: (i32, i32),
    pub vo: (i32, i32),
    pub ve: (i32, i32),
    pub pal: usize,
}

pub struct Dc {
    /// La finestra su cui disegna; 0: un'immagine (`bmp`).
    pub wnd: Hwnd,
    pub bmp: usize,
    /// Il suo (0, 0) nella superficie, e i punti che può toccare; rifatti quando le finestre si spostano (`epoch`).
    pub org: (i32, i32),
    pub vis: Region,
    pub epoch: u32,
    pub flags: u32,
    /// Fra `BeginPaint` ed `EndPaint`: solo la zona da ridisegnare, in punti del contesto.
    pub only: Option<Region>,
    pub a: Attr,
    pub saved: Vec<Attr>,
    /// La stampante (`print.rs`).
    pub paper: Option<alloc::boxed::Box<print::Paper>>,
    pub path: Option<path::Path>,
}

impl Dc {
    pub fn new(s: &mut State, wnd: Hwnd) -> Dc {
        let [pen, brush, font, pal] = [7, 0, 13, 15].map(|i| stock(s, i));
        let bmp = if wnd == 0 { stock(s, 21) } else { 0 };
        let a = Attr { pen, brush, font, fg: 0, bg: 0xFF_FFFF, opaque: true, align: 0, rop: 13, pos: (0, 0), clip: None, brush_org: (0, 0), stretch: 1, fill: 1, extra: 0, mode: 1, wo: (0, 0), we: (1, 1), vo: (0, 0), ve: (1, 1), pal };
        Dc { wnd, bmp, org: (0, 0), vis: Region::default(), epoch: u32::MAX, flags: 0, only: None, a, saved: Vec::new(), paper: None, path: None }
    }
    pub fn p(&self, x: i32, y: i32) -> (i32, i32) {
        let a = &self.a;
        let f = |v: i32, wo: i32, we: i32, vo: i32, ve: i32| if we == ve { v.wrapping_sub(wo).wrapping_add(vo) } else { ((v as i64 - wo as i64) * ve as i64 / we as i64) as i32 + vo };
        (f(x, a.wo.0, a.we.0, a.vo.0, a.ve.0), f(y, a.wo.1, a.we.1, a.vo.1, a.ve.1))
    }
    pub fn back(&self, x: i32, y: i32) -> (i32, i32) {
        let a = &self.a;
        let f = |v: i32, wo: i32, we: i32, vo: i32, ve: i32| ((v as i64 - vo as i64) * we as i64 / ve as i64) as i32 + wo;
        (f(x, a.wo.0, a.we.0, a.vo.0, a.ve.0), f(y, a.wo.1, a.we.1, a.vo.1, a.ve.1))
    }
    /// Una lunghezza.
    pub fn len(&self, v: i32) -> i32 {
        if self.a.we.0 == self.a.ve.0 { v } else { (v as i64 * self.a.ve.0 as i64 / self.a.we.0 as i64) as i32 }
    }
    pub fn r(&self, l: i32, t: i32, r: i32, b: i32) -> Rect {
        let (a, b) = (self.p(l, t), self.p(r, b));
        Rect::new(a.0, a.1, b.0, b.1).norm()
    }
}

/// Un disegno in corso: la superficie, la zona, gli attributi.
pub struct Job {
    pub s: Surf,
    pub clip: Region,
    pub org: (i32, i32),
    pub rop: u8,
    pub brush: Ink,
    pub brush_org: (i32, i32),
    /// Stile, spessore, colore.
    pub pen: (u32, i32, u32),
    /// Vedi `Pen::keep`.
    pub keep: bool,
}

impl Job {
    pub fn pen(&self) -> Pen<'_> {
        Pen { s: self.s, clip: &self.clip, rop: self.rop, org: self.brush_org, keep: self.keep }
    }
}

impl State {
    pub fn job(&mut self, h: usize) -> Option<Job> {
        paint::refresh(self, h);
        let d = self.dcs.get(h)?;
        let mut clip = d.vis.clone();
        for r in [&d.a.clip, &d.only].into_iter().flatten() {
            let mut r = r.clone();
            r.shift(d.org.0, d.org.1);
            clip = clip.and(&r);
        }
        let s = match self.gdi.get(d.bmp) {
            Some(Gdi::Bitmap(b)) if d.wnd == 0 => {
                clip = Region::of(b.surf().rect()).and(&clip);
                b.surf()
            }
            _ => {
                let s = self.wnds.get(paint::top(self, d.wnd))?.surf.as_ref()?.surf();
                clip.clip(&s.rect());
                s
            }
        };
        let brush = match self.gdi.get(d.a.brush) {
            Some(Gdi::Brush(Ink::Hatch(k, c, _))) => Ink::Hatch(*k, *c, d.a.opaque.then_some(d.a.bg)),
            Some(Gdi::Brush(i)) => i.clone(),
            _ => Ink::None,
        };
        let pen = match self.gdi.get(d.a.pen) {
            Some(Gdi::Pen(st, w, c)) => (*st, d.len(*w), *c),
            _ => (5, 0, 0),
        };
        Some(Job { s, clip, org: d.org, rop: d.a.rop as u8, brush, brush_org: (d.org.0 + d.a.brush_org.0, d.org.1 + d.a.brush_org.1), pen, keep: false })
    }

    /// Ha disegnato in `r` (punti del contesto): se è una finestra, quel pezzo va mostrato.
    pub fn done(&mut self, h: usize, r: Rect) {
        let Some(d) = self.dcs.get(h) else { return };
        let (r, w) = (r.at(d.org.0, d.org.1), d.wnd);
        if w != 0 {
            let t = paint::top(self, w);
            if let Some(t) = self.wnds.get_mut(t) {
                t.dirty = t.dirty.or(&r);
            }
        }
    }

    pub fn ink(&self, brush: usize) -> Ink {
        match self.gdi.get(brush) {
            Some(Gdi::Brush(i)) => i.clone(),
            _ => Ink::None,
        }
    }
    pub fn bitmap(&self, h: usize) -> Option<&Bitmap> {
        match self.gdi.get(h) {
            Some(Gdi::Bitmap(b)) => Some(b),
            _ => None,
        }
    }
    pub fn region(&self, h: usize) -> Option<&Region> {
        match self.gdi.get(h) {
            Some(Gdi::Region(r)) => Some(r),
            _ => None,
        }
    }
    /// Disegna in un contesto: `f` riceve il lavoro e il contesto, e dice che pezzo ha toccato.
    pub fn draw(&mut self, h: usize, f: impl FnOnce(&Job, &mut Dc) -> Rect) -> i32 {
        let Some(j) = self.job(h) else { return 0 };
        let Some(d) = self.dcs.get_mut(h) else { return 0 };
        let r = f(&j, d);
        self.done(h, r);
        1
    }
}

/// I colori di sistema (`COLOR_…`), presi dalla carta e dall'inchiostro del giorno.
pub const COLORS: [u32; 31] = [
    0xE9EAEB, 0xE9EAEB, 0xF3F1EE, 0xF3F1EE, 0xFFFFFF, 0xFFFFFF, 0x9FA4AB, 0x0D1B2E, 0x0D1B2E, 0x0D1B2E, 0xC9CBCF, 0xC9CBCF, 0xE3E4E5, 0x2B59E8, 0xFFFFFF, 0xF3F1EE,
    0x9FA4AB, 0x6E7681, 0x0D1B2E, 0x5C6673, 0xFFFFFF, 0x6E7681, 0xE3E4E5, 0x0D1B2E, 0xFFFFFF, 0xF3F1EE, 0x2B59E8, 0xF3F1EE, 0xF3F1EE, 0x2B59E8, 0xF3F1EE,
];
/// Fondo delle finestre di dialogo e dei controlli.
pub const FACE: usize = 15;

/// Oggetti già pronti: 0..19 quelli di `GetStockObject`, 21 l'immagine di un contesto nuovo, da 32 i pennelli di sistema.
pub fn stock(s: &mut State, i: usize) -> usize {
    static mut MADE: [usize; 64] = [0; 64];
    // SAFETY: chi chiama ha `State`, quindi la serratura.
    unsafe {
        if i >= 63 || MADE[i] != 0 {
            return if i >= 63 { 0 } else { MADE[i] };
        }
        let o = match i {
            0..=4 => Gdi::Brush(Ink::Solid([0xFF_FFFF, 0xC0_C0C0, 0x80_8080, 0x40_4040, 0][i])),
            5 => Gdi::Brush(Ink::None),
            6 | 7 => Gdi::Pen(0, 0, if i == 6 { 0xFF_FFFF } else { 0 }),
            8 => Gdi::Pen(5, 0, 0),
            15 => pal::fixed(),
            10..=17 => {
                let mut l = [0u8; 92];
                l[..4].copy_from_slice(&(-13i32).to_le_bytes());
                l[16..20].copy_from_slice(&400i32.to_le_bytes());
                for (k, c) in if matches!(i, 10 | 11 | 16) { "Consolas" } else { "Segoe UI" }.encode_utf16().enumerate() {
                    l[28 + 2 * k..30 + 2 * k].copy_from_slice(&c.to_le_bytes());
                }
                text::font(s, &l)
            }
            18 | 19 => if i == 18 { Gdi::Brush(Ink::Solid(0xFF_FFFF)) } else { Gdi::Pen(0, 0, 0) },
            21 => Bitmap::new(1, 1, 1, false, false).map_or(Gdi::Brush(Ink::None), Gdi::Bitmap),
            32.. => Gdi::Brush(Ink::Solid(COLORS[(i - 32).min(30)])),
            _ => return 0,
        };
        MADE[i] = s.gdi.add(o);
        MADE[i]
    }
}

fn add(o: Gdi) -> usize {
    st(|s| s.gdi.add(o))
}

/// Punti del programma, in punti della superficie.
unsafe fn points(d: &Dc, p: *const (i32, i32), n: i32) -> Vec<(i32, i32)> {
    (0..n.max(0) as usize).map(|i| { let q = *p.add(i); let q = d.p(q.0, q.1); (q.0 + d.org.0, q.1 + d.org.1) }).collect()
}
pub fn hull(p: &[(i32, i32)], w: i32) -> Rect {
    p.iter().fold(Rect::default(), |r, p| r.or(&Rect::new(p.0, p.1, p.0 + 1, p.1 + 1))).grow(w + 1, w + 1)
}
fn dash(style: u32) -> &'static [i32] {
    match style & 15 {
        1 => &[18, 6],
        2 => &[3, 3],
        3 => &[9, 6, 3, 6],
        4 => &[9, 3, 3, 3, 3, 3],
        7 => &[1, 1],
        _ => &[],
    }
}

/// Contorno e riempimento di una spezzata, in punti della superficie.
pub fn stroke(j: &Job, p: &[(i32, i32)], closed: bool) {
    let (st, w, c) = j.pen;
    if st & 15 == 5 || p.len() < 2 {
        return;
    }
    if w > 1 {
        return j.pen().thick(p, closed, w, &Ink::Solid(c));
    }
    let k = if closed { p.len() } else { p.len() - 1 };
    (0..k).for_each(|i| j.pen().line(p[i], p[(i + 1) % p.len()], c, dash(st)));
}

/// Ellissi, settori, rettangoli tondi: riempiti e poi contornati, con i bordi sfumati.
fn shape(j: &Job, segs: &[Seg], inner: &[Seg]) {
    let (st, _, c) = j.pen;
    if st & 15 == 5 {
        return j.pen().path(segs, &j.brush);
    }
    // Il contorno è la figura intera meno quella dentro.
    if let (Some(mut a), Some(b)) = (raster::path_mask(segs, 1.0, 1.0, 0.0, 0.0), raster::path_mask(inner, 1.0, 1.0, 0.0, 0.0)) {
        j.pen().mask(&b, 0, 0, &j.brush);
        for y in 0..b.h {
            for x in 0..b.w {
                let (u, v) = (x + b.ox - a.ox, y + b.oy - a.oy);
                if u >= 0 && v >= 0 && u < a.w && v < a.h {
                    let at = (v * a.w + u) as usize;
                    a.a[at] = a.a[at].saturating_sub(b.a[(y * b.w + x) as usize]);
                }
            }
        }
        j.pen().mask(&a, 0, 0, &Ink::Solid(c));
    }
}

/// Arco di ellisse dentro `r` fra due direzioni, in senso antiorario, come punti.
fn arc(r: Rect, a: (i32, i32), b: (i32, i32)) -> Vec<(i32, i32)> {
    let (cx, cy, rx, ry) = ((r.l + r.r) as f32 / 2.0, (r.t + r.b) as f32 / 2.0, r.w() as f32 / 2.0, r.h() as f32 / 2.0);
    let ang = |p: (i32, i32)| libm::atan2f(-(p.1 as f32 - cy) / ry.max(0.5), (p.0 as f32 - cx) / rx.max(0.5));
    let (from, mut to) = (ang(a), ang(b));
    if to <= from {
        to += 2.0 * core::f32::consts::PI;
    }
    let n = ((to - from) * rx.max(ry) / 2.0).clamp(4.0, 720.0) as i32;
    (0..=n).map(|i| { let t = from + (to - from) * i as f32 / n as f32; (libm::roundf(cx + rx * libm::cosf(t)) as i32, libm::roundf(cy - ry * libm::sinf(t)) as i32) }).collect()
}

/// `BITMAPINFO`: larghezza, altezza (negativa: dall'alto), bit, inizio dei punti, tavolozza.
pub unsafe fn info(p: *const u8, tint: Option<Vec<u32>>) -> Option<(i32, i32, u32, usize, Vec<u32>)> {
    let g = |o: usize| (p.add(o) as *const i32).read_unaligned();
    let size = g(0) as usize;
    if size == 12 {
        let (w, h, bpp) = ((p.add(4) as *const u16).read_unaligned() as i32, (p.add(6) as *const u16).read_unaligned() as i32, (p.add(10) as *const u16).read_unaligned() as u32);
        let n = if bpp <= 8 { 1usize << bpp } else { 0 };
        return Some((w, h, bpp, 12 + 3 * n, (0..n).map(|i| *p.add(12 + 3 * i) as u32 | (*p.add(13 + 3 * i) as u32) << 8 | (*p.add(14 + 3 * i) as u32) << 16).collect()));
    }
    let (w, h, bpp, how) = (g(4), g(8), (p.add(14) as *const u16).read_unaligned() as u32, g(16));
    // Solo senza compressione, o con le maschere solite (`BI_BITFIELDS`).
    if size < 40 || !matches!(how, 0 | 3) {
        return None;
    }
    let n = if bpp > 8 { 0 } else if g(32) == 0 { 1 << bpp } else { (g(32) as usize).min(1 << bpp) };
    let after = size + if tint.is_some() { 2 * n } else { 4 * n } + if how == 3 && size == 40 { 12 } else { 0 };
    let mut pal: Vec<u32> = match tint {
        // `DIB_PAL_COLORS`: numeri nella tavolozza del contesto.
        Some(t) => (0..n).map(|i| t.get((p.add(size + 2 * i) as *const u16).read_unaligned() as usize).copied().unwrap_or(0)).collect(),
        _ => (0..n).map(|i| g(size + 4 * i) as u32 & 0xFF_FFFF).collect(),
    };
    pal.resize(if bpp <= 8 { 256 } else { 0 }, 0);
    Some((w, h, bpp, after, pal))
}

/// Una superficie sopra i punti di un `BITMAPINFO` del programma.
unsafe fn over_bits(p: *const u8, bits: *const u8, tint: Option<Vec<u32>>, rows: Option<i32>) -> Option<Bitmap> {
    let (w, h, bpp, _, pal) = info(p, tint)?;
    let mut b = Bitmap::new(1, 1, bpp, h > 0, true)?;
    (b.w, b.h, b.step) = (w.max(1), rows.unwrap_or(h.saturating_abs()).max(1), ((w.max(1) as i64 * b.bpp as i64 + 31) / 32 * 4) as isize);
    b.bits = bits as *mut u8;
    if b.bpp <= 8 {
        b.pal = pal;
    }
    Some(b)
}

/// Da un contesto a un altro. Le operazioni che non leggono la sorgente vanno senza (`src` 0).
unsafe fn copy_dc(to: usize, d: [i32; 4], src: usize, f: [i32; 4], mix: impl Fn(&Ink) -> Option<Mix<'_>>) -> i32 {
    st(|s| {
        let Some(j) = s.job(src) else { return 0 };
        let (from, so) = (s.dcs.get(src), j.s);
        let Some(from) = from else { return 0 };
        let r = from.r(f[0], f[1], f[0].wrapping_add(f[2]), f[1].wrapping_add(f[3])).at(from.org.0, from.org.1);
        let r = Rect::new(if f[2] < 0 { r.r } else { r.l }, if f[3] < 0 { r.b } else { r.t }, if f[2] < 0 { r.l } else { r.r }, if f[3] < 0 { r.t } else { r.b });
        let (mono, bk) = (from.wnd == 0 && s.bitmap(from.bmp).is_some_and(Bitmap::mono), from.a.bg);
        let Some(mut j) = s.job(to) else { return 0 };
        let Some(d2) = s.dcs.get(to) else { return 0 };
        // Fra bianco e nero e colori: i due colori sono quelli di testo e fondo del contesto a colori.
        let pair = [d2.a.fg, d2.a.bg];
        let mut so = so;
        let to_mono = d2.wnd == 0 && s.bitmap(d2.bmp).is_some_and(Bitmap::mono);
        if mono && !to_mono {
            so.pal = pair.as_ptr();
        } else if to_mono && !mono {
            j.s.key = Some(bk);
        }
        let q = d2.r(d[0], d[1], d[0].wrapping_add(d[2]), d[1].wrapping_add(d[3]));
        let dr = q.at(d2.org.0, d2.org.1);
        let dr = Rect::new(if d[2] < 0 { dr.r } else { dr.l }, if d[3] < 0 { dr.b } else { dr.t }, if d[2] < 0 { dr.l } else { dr.r }, if d[3] < 0 { dr.t } else { dr.b });
        let smooth = d2.a.stretch == 4;
        let Some(m) = mix(&j.brush) else { return 0 };
        blit(&j.pen(), dr, so, r, smooth, m);
        s.done(to, q);
        1
    })
}

w! {
    // ---- Contesti ----
    fn CreateCompatibleDC(_h: usize) -> usize {
        st(|s| { let mut d = Dc::new(s, 0); d.vis = Region::of(Rect::size(1 << 15, 1 << 15)); s.dcs.add(d) })
    }
    fn DeleteDC(h: usize) -> i32 { st(|s| s.dcs.remove(h).is_some() as i32) }
    fn SaveDC(h: usize) -> i32 {
        st(|s| s.dcs.get_mut(h).map_or(0, |d| { let a = d.a.clone(); d.saved.push(a); d.saved.len() as i32 }))
    }
    fn RestoreDC(h: usize, n: i32) -> i32 {
        st(|s| {
            let Some(d) = s.dcs.get_mut(h) else { return 0 };
            let at = if n < 0 { d.saved.len() as i32 + n } else { n - 1 };
            if at < 0 || at as usize >= d.saved.len() {
                return 0;
            }
            d.a = d.saved.swap_remove(at as usize);
            d.saved.truncate(at as usize);
            1
        })
    }
    fn SelectObject(h: usize, o: usize) -> usize {
        st(|s| {
            let kind = match s.gdi.get(o) { Some(g) => g, None => return 0 };
            let Some(d) = s.dcs.get_mut(h) else { return 0 };
            let at = match kind {
                Gdi::Pen(..) => &mut d.a.pen,
                Gdi::Brush(_) => &mut d.a.brush,
                Gdi::Font(..) => &mut d.a.font,
                Gdi::Bitmap(_) if d.wnd == 0 => &mut d.bmp,
                Gdi::Bitmap(_) => return 0,
                Gdi::Region(r) => {
                    d.a.clip = Some(r.clone());
                    return r.kind() as usize;
                }
                Gdi::Palette(_) => return 0,
            };
            core::mem::replace(at, o)
        })
    }
    fn GetCurrentObject(h: usize, what: u32) -> usize {
        st(|s| s.dcs.get(h).map_or(0, |d| match what { 1 => d.a.pen, 2 => d.a.brush, 5 => d.a.pal, 6 => d.a.font, 7 => d.bmp, _ => 0 }))
    }
    fn DeleteObject(o: usize) -> i32 {
        st(|s| {
            // Quelli già pronti restano.
            if (0..63).any(|i| i < 22 && i != 9 && i != 20 && stock(s, i) == o) || (32..63).any(|i| stock(s, i) == o) {
                return 1;
            }
            s.gdi.remove(o).is_some() as i32
        })
    }
    fn GetStockObject(i: i32) -> usize { if (0..20).contains(&i) { st(|s| stock(s, i as usize)) } else { 0 } }
    fn GetSysColor(i: i32) -> u32 { swap(COLORS.get(i as usize).copied().unwrap_or(0)) }
    fn GetSysColorBrush(i: i32) -> usize { if (0..31).contains(&i) { st(|s| stock(s, 32 + i as usize)) } else { 0 } }
    fn GetObjectType(o: usize) -> u32 {
        st(|s| match s.gdi.get(o) {
            Some(Gdi::Pen(..)) => 1,
            Some(Gdi::Brush(_)) => 2,
            Some(Gdi::Font(..)) => 6,
            Some(Gdi::Bitmap(_)) => 7,
            Some(Gdi::Region(_)) => 8,
            Some(Gdi::Palette(_)) => 5,
            None => s.dcs.get(o).map_or(0, |d| if d.wnd == 0 && d.paper.is_none() { 10 } else { 3 }),
        })
    }
    fn GetObjectW(o: usize, n: i32, to: *mut u8) -> i32 {
        st(|s| {
            let v = |b: &[u8]| {
                if !to.is_null() {
                    core::ptr::copy_nonoverlapping(b.as_ptr(), to, b.len().min(n.max(0) as usize));
                }
                b.len() as i32
            };
            let le = |l: &[u32]| l.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
            match s.gdi.get(o) {
                Some(Gdi::Font(_, l)) => v(l),
                Some(Gdi::Pen(st, w, c)) => v(&le(&[*st, *w as u32, 0, swap(*c)])),
                Some(Gdi::Brush(i)) => v(&match i { Ink::Solid(c) => le(&[0, swap(*c), 0, 0]), Ink::Hatch(k, c, _) => le(&[2, swap(*c), *k, 0]), Ink::None => le(&[1, 0, 0, 0]), _ => le(&[3, 0, 0, 0]) }[..8 + P]),
                Some(Gdi::Bitmap(b)) => {
                    let mut x = le(&[0, b.w as u32, b.h as u32, b.step as u32, 1 | b.bpp << 16, 0]);
                    x.truncate(off(24, 20));
                    x.extend((if b.dib { b.bits as usize } else { 0 }).to_le_bytes());
                    if b.dib && n >= off(104, 84) as i32 {
                        x.extend(le(&[40, b.w as u32, if b.up { b.h } else { -b.h } as u32, 1 | b.bpp << 16, 0, (b.step * b.h as isize) as u32, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0][..off(18, 15)]));
                    }
                    v(&x)
                }
                Some(Gdi::Palette(p)) => v(&(p.len() as u16).to_le_bytes()),
                _ => 0,
            }
        })
    }
    fn GetObjectA(o: usize, n: i32, to: *mut u8) -> i32 {
        // Solo il nome del carattere cambia: 32 lettere strette.
        let mut l = [0u8; 92];
        if st(|s| !matches!(s.gdi.get(o), Some(Gdi::Font(..)))) {
            return GetObjectW(o, n, to);
        }
        GetObjectW(o, 92, l.as_mut_ptr());
        let name = narrow(units(l[28..].as_ptr() as *const u16));
        l[28..60].fill(0);
        l[28..28 + name.len().min(31)].copy_from_slice(&name[..name.len().min(31)]);
        if !to.is_null() {
            core::ptr::copy_nonoverlapping(l.as_ptr(), to, 60.min(n.max(0) as usize));
        }
        60
    }

    // ---- Attributi ----
    fn SetTextColor(h: usize, c: u32) -> u32 { st(|s| s.dcs.get_mut(h).map_or(!0, |d| swap(core::mem::replace(&mut d.a.fg, swap(c))))) }
    fn SetBkColor(h: usize, c: u32) -> u32 { st(|s| s.dcs.get_mut(h).map_or(!0, |d| swap(core::mem::replace(&mut d.a.bg, swap(c))))) }
    fn GetTextColor(h: usize) -> u32 { st(|s| s.dcs.get(h).map_or(!0, |d| swap(d.a.fg))) }
    fn GetBkColor(h: usize) -> u32 { st(|s| s.dcs.get(h).map_or(!0, |d| swap(d.a.bg))) }
    // Il pennello e la penna «del contesto» sono uno per tutti: chi li usa ci mette il colore ogni volta.
    fn SetDCBrushColor(_h: usize, c: u32) -> u32 { st(|s| { let i = stock(s, 18); if let Some(Gdi::Brush(Ink::Solid(o))) = s.gdi.get_mut(i) { swap(core::mem::replace(o, swap(c))) } else { !0 } }) }
    fn GetDCBrushColor(_h: usize) -> u32 { st(|s| { let i = stock(s, 18); if let Ink::Solid(c) = s.ink(i) { swap(c) } else { !0 } }) }
    fn SetDCPenColor(_h: usize, c: u32) -> u32 { st(|s| { let i = stock(s, 19); if let Some(Gdi::Pen(.., o)) = s.gdi.get_mut(i) { swap(core::mem::replace(o, swap(c))) } else { !0 } }) }
    fn SetBkMode(h: usize, m: i32) -> i32 { st(|s| s.dcs.get_mut(h).map_or(0, |d| core::mem::replace(&mut d.a.opaque, m == 2) as i32 + 1)) }
    fn GetBkMode(h: usize) -> i32 { st(|s| s.dcs.get(h).map_or(0, |d| d.a.opaque as i32 + 1)) }
    fn SetTextAlign(h: usize, m: u32) -> u32 { st(|s| s.dcs.get_mut(h).map_or(!0, |d| core::mem::replace(&mut d.a.align, m))) }
    fn GetTextAlign(h: usize) -> u32 { st(|s| s.dcs.get(h).map_or(!0, |d| d.a.align)) }
    fn SetTextCharacterExtra(h: usize, m: i32) -> i32 { st(|s| s.dcs.get_mut(h).map_or(0, |d| core::mem::replace(&mut d.a.extra, m))) }
    fn SetROP2(h: usize, m: i32) -> i32 { st(|s| s.dcs.get_mut(h).filter(|_| (1..=16).contains(&m)).map_or(0, |d| core::mem::replace(&mut d.a.rop, m))) }
    fn GetROP2(h: usize) -> i32 { st(|s| s.dcs.get(h).map_or(0, |d| d.a.rop)) }
    fn GetPolyFillMode(h: usize) -> i32 { st(|s| s.dcs.get(h).map_or(0, |d| d.a.fill)) }
    fn CopyMetaFileW(_m: usize, _p: usize) -> usize { 0 }
    fn SetPolyFillMode(h: usize, m: i32) -> i32 { st(|s| s.dcs.get_mut(h).map_or(0, |d| core::mem::replace(&mut d.a.fill, m))) }
    fn SetStretchBltMode(h: usize, m: i32) -> i32 { st(|s| s.dcs.get_mut(h).map_or(0, |d| core::mem::replace(&mut d.a.stretch, m))) }
    fn GetStretchBltMode(h: usize) -> i32 { st(|s| s.dcs.get(h).map_or(0, |d| d.a.stretch)) }
    fn SetBrushOrgEx(h: usize, x: i32, y: i32, old: *mut (i32, i32)) -> i32 {
        st(|s| s.dcs.get_mut(h).map_or(0, |d| { let o = core::mem::replace(&mut d.a.brush_org, (x, y)); if !old.is_null() { *old = o; } 1 }))
    }
    fn SetGraphicsMode(_h: usize, _m: i32) -> i32 { 1 }
    fn SetLayout(_h: usize, _m: u32) -> u32 { 0 }
    fn GetLayout(_h: usize) -> u32 { 0 }
    fn SetMapMode(h: usize, m: i32) -> i32 {
        st(|s| s.dcs.get_mut(h).map_or(0, |d| {
            // Punti su un foglio, con l'alto positivo; le altre due le misura il programma.
            let dpi = d.paper.as_ref().map_or(96, |p| p.caps(88));
            let per = match m { 2 => 254, 3 => 2540, 4 => 100, 5 => 1000, 6 => 1440, _ => 1 };
            (d.a.we, d.a.ve) = if per > 1 { ((per, per), (dpi, -dpi)) } else { ((1, 1), (1, 1)) };
            core::mem::replace(&mut d.a.mode, m)
        }))
    }
    fn GetMapMode(h: usize) -> i32 { st(|s| s.dcs.get(h).map_or(0, |d| d.a.mode)) }
    fn SetWindowOrgEx(h: usize, x: i32, y: i32, old: *mut (i32, i32)) -> i32 { origin(h, x, y, old, |a| &mut a.wo) }
    fn SetViewportOrgEx(h: usize, x: i32, y: i32, old: *mut (i32, i32)) -> i32 { origin(h, x, y, old, |a| &mut a.vo) }
    fn OffsetViewportOrgEx(h: usize, x: i32, y: i32, old: *mut (i32, i32)) -> i32 {
        let p = st(|s| s.dcs.get(h).map_or((0, 0), |d| d.a.vo));
        origin(h, p.0 + x, p.1 + y, old, |a| &mut a.vo)
    }
    fn OffsetWindowOrgEx(h: usize, x: i32, y: i32, old: *mut (i32, i32)) -> i32 {
        let p = st(|s| s.dcs.get(h).map_or((0, 0), |d| d.a.wo));
        origin(h, p.0 + x, p.1 + y, old, |a| &mut a.wo)
    }
    fn ScaleWindowExtEx(h: usize, x: i32, dx: i32, y: i32, dy: i32, old: *mut (i32, i32)) -> i32 { let e = st(|s| s.dcs.get(h).map_or((1, 1), |d| d.a.we)); if dx == 0 || dy == 0 { 0 } else { extent(h, e.0 * x / dx, e.1 * y / dy, old, |a| &mut a.we) } }
    fn ScaleViewportExtEx(h: usize, x: i32, dx: i32, y: i32, dy: i32, old: *mut (i32, i32)) -> i32 { let e = st(|s| s.dcs.get(h).map_or((1, 1), |d| d.a.ve)); if dx == 0 || dy == 0 { 0 } else { extent(h, e.0 * x / dx, e.1 * y / dy, old, |a| &mut a.ve) } }
    fn SetWindowExtEx(h: usize, x: i32, y: i32, old: *mut (i32, i32)) -> i32 { extent(h, x, y, old, |a| &mut a.we) }
    fn SetViewportExtEx(h: usize, x: i32, y: i32, old: *mut (i32, i32)) -> i32 { extent(h, x, y, old, |a| &mut a.ve) }
    fn GetWindowOrgEx(h: usize, p: *mut (i32, i32)) -> i32 { st(|s| s.dcs.get(h).map_or(0, |d| { *p = d.a.wo; 1 })) }
    fn GetViewportOrgEx(h: usize, p: *mut (i32, i32)) -> i32 { st(|s| s.dcs.get(h).map_or(0, |d| { *p = d.a.vo; 1 })) }
    fn GetWindowExtEx(h: usize, p: *mut (i32, i32)) -> i32 { st(|s| s.dcs.get(h).map_or(0, |d| { *p = d.a.we; 1 })) }
    fn GetViewportExtEx(h: usize, p: *mut (i32, i32)) -> i32 { st(|s| s.dcs.get(h).map_or(0, |d| { *p = d.a.ve; 1 })) }
    fn LPtoDP(h: usize, p: *mut (i32, i32), n: i32) -> i32 {
        st(|s| s.dcs.get(h).map_or(0, |d| { (0..n.max(0) as usize).for_each(|i| *p.add(i) = d.p((*p.add(i)).0, (*p.add(i)).1)); 1 }))
    }
    fn DPtoLP(h: usize, p: *mut (i32, i32), n: i32) -> i32 {
        st(|s| s.dcs.get(h).map_or(0, |d| { (0..n.max(0) as usize).for_each(|i| *p.add(i) = d.back((*p.add(i)).0, (*p.add(i)).1)); 1 }))
    }
    fn GetDeviceCaps(h: usize, i: i32) -> i32 {
        if let Some(v) = st(|s| Some(s.dcs.get(h)?.paper.as_ref()?.caps(i))) { return v; }
        let (w, h) = msg::screen();
        match i { 0 => 0x4000, 2 => 1, 4 => w * 254 / 960, 6 => h * 254 / 960, 8 | 118 => w, 10 | 117 => h, 12 => 32, 14 => 1, 24 => -1, 26 => 0, 28 => 0x1FF, 30 | 32 => 0xFF, 34 => 0x7807, 36 => 1, 38 => 0x7E99, 40 | 42 => 36, 44 => 51, 88 | 90 => 96, 116 => 60, 120 => 255, _ => 0 }
    }

    // ---- Penne, pennelli, immagini ----
    fn CreatePen(style: i32, w: i32, c: u32) -> usize { add(Gdi::Pen(style as u32, w.clamp(0, 4096), swap(c))) }
    fn CreatePenIndirect(p: *const [i32; 4]) -> usize { CreatePen((*p)[0], (*p)[1], (*p)[3] as u32) }
    fn ExtCreatePen(style: u32, w: u32, b: *const [u32; 4], _n: u32, _d: *const u32) -> usize { CreatePen((style & 15) as i32, w as i32, (*b)[1]) }
    fn CreateSolidBrush(c: u32) -> usize { add(Gdi::Brush(Ink::Solid(swap(c)))) }
    fn CreateHatchBrush(k: i32, c: u32) -> usize { add(Gdi::Brush(Ink::Hatch(k as u32, swap(c), None))) }
    fn CreatePatternBrush(b: usize) -> usize {
        st(|s| {
            let Some(b) = s.bitmap(b) else { return 0 };
            let f = b.surf();
            let px = (0..b.h).flat_map(|y| (0..b.w).map(move |x| f.get(x, y))).collect();
            let i = Ink::Pattern(Rc::new(Pattern { w: b.w, h: b.h, px }));
            s.gdi.add(Gdi::Brush(i))
        })
    }
    fn CreateBrushIndirect(p: *const C3<u32, u32, usize>) -> usize {
        match (*p).0 { 0 => CreateSolidBrush((*p).1), 1 => GetStockObject(5), 2 => CreateHatchBrush((*p).2 as i32, (*p).1), 3 => CreatePatternBrush((*p).2), _ => 0 }
    }
    fn CreateCompatibleBitmap(h: usize, w: i32, t: i32) -> usize {
        // Uguale a quella del contesto: bianca e nera se lo è.
        let mono = st(|s| s.dcs.get(h).is_some_and(|d| d.wnd == 0 && s.bitmap(d.bmp).is_some_and(Bitmap::mono)));
        CreateBitmap(w, t, 1, if mono { 1 } else { 32 }, core::ptr::null())
    }
    fn CreateDiscardableBitmap(h: usize, w: i32, t: i32) -> usize { CreateCompatibleBitmap(h, w, t) }
    fn CreateBitmap(w: i32, h: i32, _planes: u32, bpp: u32, bits: *const u8) -> usize {
        let Some(b) = Bitmap::new(w, h, bpp, false, false) else { return 0 };
        if !bits.is_null() {
            // Qui le righe sono multipli di 2 byte.
            let n = ((b.w as usize * b.bpp as usize + 15) / 16) * 2;
            (0..b.h as usize).for_each(|y| core::ptr::copy_nonoverlapping(bits.add(y * n), b.bits.add(y * b.step as usize), n));
        }
        add(Gdi::Bitmap(b))
    }
    fn CreateBitmapIndirect(p: *const u8) -> usize {
        let g = |o: usize| (p.add(o) as *const i32).read_unaligned();
        CreateBitmap(g(4), g(8), 1, g(16) as u32 >> 16, (p.add(off(24, 20)) as *const *const u8).read_unaligned())
    }
    fn CreateDIBSection(dc: usize, p: *const u8, rgb: u32, out: *mut *mut u8, file: usize, at: u32) -> usize {
        let Some((w, h, bpp, _, pal)) = info(p, pal::of(dc, rgb)) else { return 0 };
        let b = if file != 0 { over_bits(p, core::ptr::null(), pal::of(dc, rgb), None) } else { Bitmap::new(w, h.saturating_abs(), bpp, h > 0, true) };
        let Some(mut b) = b else { return 0 };
        // Chrome disegna le finestre trasparenti in una memoria in comune. Una vista comincia solo ogni 64 KB.
        if file != 0 {
            let v = MapViewOfFile(file, 6, 0, at & !0xFFFF, (at & 0xFFFF) as usize + b.bytes());
            if v.is_null() { return 0; }
            (b.bits, b._view) = (v.add((at & 0xFFFF) as usize), Some(View(v)));
        }
        if bpp <= 8 {
            b.pal = pal;
        }
        if !out.is_null() {
            *out = b.bits;
        }
        add(Gdi::Bitmap(b))
    }
    fn CreateDIBitmap(h: usize, head: *const u8, how: u32, bits: *const u8, p: *const u8, rgb: u32) -> usize {
        let g = |o: usize| (head.add(o) as *const i32).read_unaligned();
        let b = CreateCompatibleBitmap(0, g(4), g(8).saturating_abs());
        if how & 4 != 0 {
            SetDIBits(h, b, 0, g(8).unsigned_abs(), bits, p, rgb);
        }
        b
    }
    fn SetDIBits(h: usize, b: usize, first: u32, n: u32, bits: *const u8, p: *const u8, rgb: u32) -> i32 {
        let Some(f) = over_bits(p, bits, pal::of(h, rgb), Some(n as i32)) else { return 0 };
        st(|s| {
            let Some(b) = s.bitmap(b) else { return 0 };
            let (f, b, total) = (f.surf(), b.surf(), (p.add(8) as *const i32).read_unaligned());
            // `first` conta dal basso se le righe partono dal basso.
            let top = if total > 0 { total - first as i32 - n as i32 } else { first as i32 };
            for y in (0..f.h).filter(|y| (0..b.h).contains(&(y + top))) {
                (0..f.w.min(b.w)).for_each(|x| b.set(x, y + top, f.get(x, y)));
            }
            n as i32
        })
    }
    fn GetDIBits(h: usize, b: usize, first: u32, n: u32, bits: *mut u8, p: *mut u8, rgb: u32) -> i32 {
        let put = |o: usize, v: u32| (p.add(o) as *mut u32).write_unaligned(v);
        let tint = pal::of(h, rgb);
        st(|s| {
            let Some(b) = s.bitmap(b) else { return 0 };
            if (p.add(14) as *const u16).read_unaligned() == 0 {
                // Chiede solo com'è fatta.
                [(4, b.w as u32), (8, b.h as u32), (12, 1 | b.bpp << 16), (16, 0), (20, (b.step * b.h as isize) as u32)].into_iter().for_each(|(o, v)| put(o, v));
                return b.h;
            }
            if bits.is_null() {
                put(20, (((b.w as i64 * (p.add(14) as *const u16).read_unaligned() as i64 + 31) / 32 * 4) * b.h as i64) as u32);
                return b.h;
            }
            let bpp = (p.add(14) as *const u16).read_unaligned() as u32;
            if bpp <= 8 {
                (0..1usize << bpp).for_each(|i| put(40 + 4 * i, b.pal.get(i).copied().unwrap_or(i as u32 * 0xFF_FFFF / ((1 << bpp) - 1))));
            }
            let Some(f) = over_bits(p, bits, tint, Some(n as i32)) else { return 0 };
            let (f, b, total) = (f.surf(), b.surf(), (p.add(8) as *const i32).read_unaligned());
            let top = if total > 0 { total - first as i32 - n as i32 } else { first as i32 };
            for y in (0..f.h).filter(|y| (0..b.h).contains(&(y + top))) {
                (0..f.w.min(b.w)).for_each(|x| f.set(x, y, b.get(x, y + top)));
            }
            n as i32
        })
    }
    fn SetDIBColorTable(h: usize, first: u32, n: u32, c: *const u32) -> u32 {
        st(|s| {
            let b = s.dcs.get(h).map_or(0, |d| d.bmp);
            let Some(Gdi::Bitmap(b)) = s.gdi.get_mut(b) else { return 0 };
            for i in 0..n as usize {
                if let Some(p) = b.pal.get_mut(first as usize + i) {
                    *p = *c.add(i) & 0xFF_FFFF;
                }
            }
            n
        })
    }
    fn GetDIBColorTable(h: usize, first: u32, n: u32, c: *mut u32) -> u32 {
        st(|s| s.dcs.get(h).and_then(|d| s.bitmap(d.bmp)).map_or(0, |b| (0..n as usize).filter_map(|i| { *c.add(i) = *b.pal.get(first as usize + i)?; Some(()) }).count() as u32))
    }
    fn GdiFlush() -> i32 { 1 }

    // ---- Copie ----
    fn BitBlt(to: usize, x: i32, y: i32, w: i32, h: i32, src: usize, sx: i32, sy: i32, rop: u32) -> i32 {
        let t = (rop >> 16) as u8;
        // La sorgente conta solo se la tabella cambia con lei.
        if t >> 2 & 0x33 == t & 0x33 {
            return PatBlt(to, x, y, w, h, rop);
        }
        copy_dc(to, [x, y, w, h], src, [sx, sy, w, h], |b| Some(Mix::Rop(t, b)))
    }
    fn StretchBlt(to: usize, x: i32, y: i32, w: i32, h: i32, src: usize, sx: i32, sy: i32, sw: i32, sh: i32, rop: u32) -> i32 {
        copy_dc(to, [x, y, w, h], src, [sx, sy, sw, sh], |b| Some(Mix::Rop((rop >> 16) as u8, b)))
    }
    fn MaskBlt(to: usize, x: i32, y: i32, w: i32, h: i32, src: usize, sx: i32, sy: i32, _m: usize, _mx: i32, _my: i32, rop: u32) -> i32 { BitBlt(to, x, y, w, h, src, sx, sy, rop) }
    fn TransparentBlt(to: usize, x: i32, y: i32, w: i32, h: i32, src: usize, sx: i32, sy: i32, sw: i32, sh: i32, c: u32) -> i32 {
        copy_dc(to, [x, y, w, h], src, [sx, sy, sw, sh], |_| Some(Mix::Key(swap(c))))
    }
    fn GdiTransparentBlt(to: usize, x: i32, y: i32, w: i32, h: i32, src: usize, sx: i32, sy: i32, sw: i32, sh: i32, c: u32) -> i32 { TransparentBlt(to, x, y, w, h, src, sx, sy, sw, sh, c) }
    fn AlphaBlend(to: usize, x: i32, y: i32, w: i32, h: i32, src: usize, sx: i32, sy: i32, sw: i32, sh: i32, f: u32) -> i32 {
        copy_dc(to, [x, y, w, h], src, [sx, sy, sw, sh], |_| Some(Mix::Alpha(f >> 16 & 255, f >> 24 & 1 != 0)))
    }
    fn GdiAlphaBlend(to: usize, x: i32, y: i32, w: i32, h: i32, src: usize, sx: i32, sy: i32, sw: i32, sh: i32, f: u32) -> i32 { AlphaBlend(to, x, y, w, h, src, sx, sy, sw, sh, f) }
    fn PatBlt(h: usize, x: i32, y: i32, w: i32, t: i32, rop: u32) -> i32 {
        st(|s| s.draw(h, |j, d| {
            let r = d.r(x, y, x.wrapping_add(w), y.wrapping_add(t));
            let o = r.at(j.org.0, j.org.1);
            if rop >> 16 & 255 == 0xF0 { j.pen().fill(o, &j.brush) } else { patblt(&j.pen(), o, (rop >> 16) as u8, &j.brush) }
            r
        }))
    }
    fn StretchDIBits(h: usize, x: i32, y: i32, w: i32, t: i32, sx: i32, sy: i32, sw: i32, sh: i32, bits: *const u8, p: *const u8, rgb: u32, rop: u32) -> i32 {
        let Some(f) = over_bits(p, bits, pal::of(h, rgb), None) else { return 0 };
        // Le righe della sorgente si contano dal basso, se è così che stanno in memoria.
        let top = if f.up { f.h - sy - sh } else { sy };
        st(|s| s.draw(h, |j, d| {
            let r = d.r(x, y, x.wrapping_add(w), y.wrapping_add(t));
            blit(&j.pen(), r.at(j.org.0, j.org.1), f.surf(), Rect::new(sx, top, sx + sw, top + sh), d.a.stretch == 4, Mix::Rop((rop >> 16) as u8, &j.brush));
            r
        }));
        f.h
    }
    fn SetDIBitsToDevice(h: usize, x: i32, y: i32, w: u32, t: u32, sx: i32, sy: i32, first: u32, n: u32, bits: *const u8, p: *const u8, rgb: u32) -> i32 {
        let Some(f) = over_bits(p, bits, pal::of(h, rgb), Some(n as i32)) else { return 0 };
        let total = (p.add(8) as *const i32).read_unaligned();
        let top = if total > 0 { total - sy - t as i32 - (total - first as i32 - n as i32) } else { sy - first as i32 };
        st(|s| s.draw(h, |j, d| {
            let q = d.p(x, y);
            let r = Rect::size(w as i32, t as i32).at(q.0, q.1);
            blit(&j.pen(), r.at(j.org.0, j.org.1), f.surf(), Rect::new(sx, top, sx + w as i32, top + t as i32), false, Mix::Rop(0xCC, &Ink::None));
            r
        }));
        n as i32
    }

    // ---- Figure ----
    fn FillRect(h: usize, r: *const Rect, brush: usize) -> i32 {
        // Un numero piccolo è un colore di sistema più uno.
        let b = if brush < 32 && brush > 0 { GetSysColorBrush(brush as i32 - 1) } else { brush };
        let r = *r;
        st(|s| { let i = s.ink(b); s.draw(h, |j, d| { let r = d.r(r.l, r.t, r.r, r.b); j.pen().fill(r.at(j.org.0, j.org.1), &i); r }) })
    }
    fn FrameRect(h: usize, r: *const Rect, brush: usize) -> i32 {
        let r = *r;
        st(|s| {
            let i = s.ink(brush);
            s.draw(h, |j, d| { let r = d.r(r.l, r.t, r.r, r.b); frame(&j.pen(), r.at(j.org.0, j.org.1), 1, &i); r })
        })
    }
    fn InvertRect(h: usize, r: *const Rect) -> i32 { PatBlt(h, (*r).l, (*r).t, (*r).w(), (*r).h(), 0x550009) }
    fn DrawFocusRect(h: usize, r: *const Rect) -> i32 {
        let r = *r;
        st(|s| s.draw(h, |j, d| {
            // Si disegna due volte per toglierlo: è un disegno che inverte.
            let q = d.r(r.l, r.t, r.r, r.b);
            let o = q.at(j.org.0, j.org.1);
            let p = Pen { rop: 6, ..j.pen() };
            for x in o.l..o.r { [o.t, o.b - 1].into_iter().filter(|y| (x + y) & 1 == 0).for_each(|y| p.dot(x, y, 0)); }
            for y in o.t + 1..o.b - 1 { [o.l, o.r - 1].into_iter().filter(|x| (x + y) & 1 == 0).for_each(|x| p.dot(x, y, 0)); }
            q
        }))
    }
    fn Rectangle(h: usize, l: i32, t: i32, r: i32, b: i32) -> i32 {
        st(|s| s.draw(h, |j, d| {
            let q = d.r(l, t, r, b);
            let (o, w) = (q.at(j.org.0, j.org.1), if j.pen.0 & 15 == 5 { 0 } else { j.pen.1.max(1) });
            if d.record(&[(o.l, o.t), (o.r - 1, o.t), (o.r - 1, o.b - 1), (o.l, o.b - 1)], true) { return Rect::default(); }
            j.pen().fill(o.grow(-w, -w), &j.brush);
            if w == 1 && !dash(j.pen.0).is_empty() {
                stroke(j, &[(o.l, o.t), (o.r - 1, o.t), (o.r - 1, o.b - 1), (o.l, o.b - 1)], true);
            } else {
                frame(&j.pen(), o, w, &Ink::Solid(j.pen.2));
            }
            q
        }))
    }
    fn RoundRect(h: usize, l: i32, t: i32, r: i32, b: i32, w: i32, e: i32) -> i32 {
        st(|s| s.draw(h, |j, d| {
            let q = d.r(l, t, r, b);
            let (o, k) = (q.at(j.org.0, j.org.1), j.pen.1.max(1) as f32);
            let (rx, ry) = ((d.len(w).abs().min(o.w()) as f32) / 2.0, (d.len(e).abs().min(o.h()) as f32) / 2.0);
            let [x0, y0, x1, y1] = [o.l, o.t, o.r, o.b].map(|v| v as f32);
            if d.recording() { d.record(&path::flat(&round(x0, y0, x1, y1, rx, ry)), true); return Rect::default(); }
            shape(j, &round(x0, y0, x1, y1, rx, ry), &round(x0 + k, y0 + k, x1 - k, y1 - k, (rx - k).max(0.0), (ry - k).max(0.0)));
            q
        }))
    }
    fn Ellipse(h: usize, l: i32, t: i32, r: i32, b: i32) -> i32 { let (w, e) = (r.wrapping_sub(l), b.wrapping_sub(t)); RoundRect(h, l, t, r, b, w, e) }
    fn Arc(h: usize, l: i32, t: i32, r: i32, b: i32, xa: i32, ya: i32, xb: i32, yb: i32) -> i32 { sector(h, [l, t, r, b, xa, ya, xb, yb], 0) }
    fn Chord(h: usize, l: i32, t: i32, r: i32, b: i32, xa: i32, ya: i32, xb: i32, yb: i32) -> i32 { sector(h, [l, t, r, b, xa, ya, xb, yb], 1) }
    fn Pie(h: usize, l: i32, t: i32, r: i32, b: i32, xa: i32, ya: i32, xb: i32, yb: i32) -> i32 { sector(h, [l, t, r, b, xa, ya, xb, yb], 2) }
    fn MoveToEx(h: usize, x: i32, y: i32, old: *mut (i32, i32)) -> i32 {
        st(|s| s.dcs.get_mut(h).map_or(0, |d| { let o = core::mem::replace(&mut d.a.pos, (x, y)); if !old.is_null() { *old = o; } 1 }))
    }
    fn GetCurrentPositionEx(h: usize, p: *mut (i32, i32)) -> i32 { st(|s| s.dcs.get(h).map_or(0, |d| { *p = d.a.pos; 1 })) }
    fn LineTo(h: usize, x: i32, y: i32) -> i32 {
        let p = st(|s| s.dcs.get_mut(h).map(|d| core::mem::replace(&mut d.a.pos, (x, y))));
        p.map_or(0, |p| Polyline(h, [p, (x, y)].as_ptr(), 2))
    }
    fn Polyline(h: usize, p: *const (i32, i32), n: i32) -> i32 {
        st(|s| s.draw(h, |j, d| { let v = points(d, p, n); if d.record(&v, false) { return Rect::default(); } stroke(j, &v, false); hull(&v, j.pen.1).at(-j.org.0, -j.org.1) }))
    }
    fn PolylineTo(h: usize, p: *const (i32, i32), n: i32) -> i32 { (0..n.max(0) as usize).for_each(|i| { LineTo(h, (*p.add(i)).0, (*p.add(i)).1); }); 1 }
    fn Polygon(h: usize, p: *const (i32, i32), n: i32) -> i32 { PolyPolygon(h, p, &n, 1) }
    fn PolyPolygon(h: usize, p: *const (i32, i32), n: *const i32, count: i32) -> i32 {
        st(|s| s.draw(h, |j, d| {
            let mut p = p;
            let (mut segs, mut all, mut hit) = (Vec::new(), Vec::new(), Rect::default());
            for i in 0..count.max(0) as usize {
                let v = points(d, p, *n.add(i));
                p = p.add(v.len());
                if d.record(&v, true) { continue; }
                segs.extend(polygon(&v));
                hit = hit.or(&hull(&v, j.pen.1));
                all.push(v);
            }
            if hit.w() < 1 << 15 && hit.h() < 1 << 15 {
                j.pen().path(&segs, &j.brush);
            }
            all.iter().for_each(|v| stroke(j, v, true));
            hit.at(-j.org.0, -j.org.1)
        }))
    }
    fn PolyBezier(h: usize, p: *const (i32, i32), n: u32) -> i32 {
        let q = |i: usize| { let q = *p.add(i); (q.0 as f32, q.1 as f32) };
        let mut v = vec![*p];
        for k in (0..n.saturating_sub(1) as usize / 3).map(|k| 3 * k) {
            let c = [q(k), q(k + 1), q(k + 2), q(k + 3)];
            for i in 1..=24 {
                let (t, u) = (i as f32 / 24.0, 1.0 - i as f32 / 24.0);
                let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
                let s = |f: fn(&(f32, f32)) -> f32| libm::roundf((0..4).map(|i| w[i] * f(&c[i])).sum()) as i32;
                v.push((s(|p| p.0), s(|p| p.1)));
            }
        }
        Polyline(h, v.as_ptr(), v.len() as i32)
    }
    fn SetPixel(h: usize, x: i32, y: i32, c: u32) -> u32 {
        st(|s| s.draw(h, |j, d| { let p = d.p(x, y); j.pen().dot(p.0 + j.org.0, p.1 + j.org.1, swap(c)); Rect::size(1, 1).at(p.0, p.1) }));
        c
    }
    fn SetPixelV(h: usize, x: i32, y: i32, c: u32) -> i32 { SetPixel(h, x, y, c); 1 }
    fn GetPixel(h: usize, x: i32, y: i32) -> u32 {
        st(|s| {
            let Some(j) = s.job(h) else { return !0 };
            let p = s.dcs.get(h).map_or((0, 0), |d| d.p(x, y));
            let p = (p.0 + j.org.0, p.1 + j.org.1);
            if j.clip.has(p.0, p.1) { swap(j.s.get(p.0, p.1)) } else { !0 }
        })
    }
    fn GradientFill(h: usize, v: *const [i32; 4], _n: u32, m: *const [u32; 2], count: u32, how: u32) -> i32 {
        for i in 0..if how < 2 { count as usize } else { 0 } {
            let (a, b) = (*v.add((*m.add(i))[0] as usize), *v.add((*m.add(i))[1] as usize));
            let (x, y) = (b[0] - a[0], b[1] - a[1]);
            let n = if how == 0 { x } else { y };
            // Ogni colore è a 16 bit: rosso e verde in una parola, blu nell'altra.
            let ch = |p: &[i32; 4], k: usize| (p[2 + k / 2] as u32 >> (16 * (k % 2)) & 0xFFFF) as i64;
            st(|s| s.draw(h, |j, d| {
                for i in 0..n.abs() {
                    let c = (0..3).fold(0, |o, k| o << 8 | ((ch(&a, k) + (ch(&b, k) - ch(&a, k)) * i as i64 / n.abs() as i64) >> 8) as u32);
                    let at = i * n.signum();
                    let r = if how == 0 { d.r(a[0] + at, a[1], a[0] + at + 1, b[1]) } else { d.r(a[0], a[1] + at, b[0], a[1] + at + 1) };
                    j.pen().fill(r.at(j.org.0, j.org.1), &Ink::Solid(c));
                }
                d.r(a[0], a[1], b[0], b[1])
            }));
        }
        1
    }
    fn GdiGradientFill(h: usize, v: *const [i32; 4], n: u32, m: *const [u32; 2], count: u32, how: u32) -> i32 { GradientFill(h, v, n, m, count, how) }

    // ---- Zone ----
    fn CreateRectRgn(l: i32, t: i32, r: i32, b: i32) -> usize { add(Gdi::Region(Region::of(Rect::new(l, t, r, b).norm()))) }
    fn CreateRectRgnIndirect(r: *const Rect) -> usize { CreateRectRgn((*r).l, (*r).t, (*r).r, (*r).b) }
    fn CreateRoundRectRgn(l: i32, t: i32, r: i32, b: i32, _w: i32, _h: i32) -> usize { CreateRectRgn(l, t, r, b) }
    fn CreateEllipticRgn(l: i32, t: i32, r: i32, b: i32) -> usize {
        // Una riga alla volta.
        let (w, h) = ((r - l) as f32 / 2.0, (b - t) as f32 / 2.0);
        let rows = (t..b).map(|y| {
            let v = (y as f32 + 0.5 - (t as f32 + h)) / h;
            let k = libm::roundf(w * libm::sqrtf((1.0 - v * v).max(0.0))) as i32;
            Rect::new((l + r) / 2 - k, y, (l + r) / 2 + k, y + 1)
        });
        add(Gdi::Region(Region(rows.filter(|r| !r.empty()).collect())))
    }
    fn SetRectRgn(h: usize, l: i32, t: i32, r: i32, b: i32) -> i32 {
        st(|s| match s.gdi.get_mut(h) { Some(Gdi::Region(x)) => { *x = Region::of(Rect::new(l, t, r, b).norm()); 1 } _ => 0 })
    }
    fn CombineRgn(to: usize, a: usize, b: usize, how: i32) -> i32 {
        st(|s| {
            let Some(a) = s.region(a).cloned() else { return 0 };
            let b = s.region(b).cloned().unwrap_or_default();
            let mut o = a.clone();
            match how {
                1 => o = a.and(&b),
                2 => b.0.iter().for_each(|r| o.add(*r)),
                3 => { o.less(&b); let mut c = b; c.less(&a); o.0.extend(c.0); }
                4 => o.less(&b),
                _ => {}
            }
            let k = o.kind();
            match s.gdi.get_mut(to) { Some(Gdi::Region(x)) => { *x = o; k } _ => 0 }
        })
    }
    fn OffsetRgn(h: usize, x: i32, y: i32) -> i32 { st(|s| match s.gdi.get_mut(h) { Some(Gdi::Region(r)) => { r.shift(x, y); r.kind() } _ => 0 }) }
    fn GetRgnBox(h: usize, to: *mut Rect) -> i32 { st(|s| s.region(h).map_or(0, |r| { *to = r.bounds(); r.kind() })) }
    fn EqualRgn(a: usize, b: usize) -> i32 {
        st(|s| match (s.region(a), s.region(b)) { (Some(a), Some(b)) => { let (mut x, mut y) = (a.clone(), b.clone()); x.less(b); y.less(a); (x.empty() && y.empty()) as i32 } _ => 0 })
    }
    fn PtInRegion(h: usize, x: i32, y: i32) -> i32 { st(|s| s.region(h).is_some_and(|r| r.has(x, y)) as i32) }
    fn RectInRegion(h: usize, r: *const Rect) -> i32 { st(|s| s.region(h).is_some_and(|x| x.0.iter().any(|a| !a.and(&*r).empty())) as i32) }
    fn FillRgn(h: usize, rgn: usize, brush: usize) -> i32 {
        for r in st(|s| s.region(rgn).cloned()).unwrap_or_default().0 {
            FillRect(h, &r, brush);
        }
        1
    }
    fn PaintRgn(h: usize, rgn: usize) -> i32 { FillRgn(h, rgn, GetCurrentObject(h, 2)) }
    fn FrameRgn(h: usize, rgn: usize, brush: usize, _w: i32, _h: i32) -> i32 { let mut r = Rect::default(); GetRgnBox(rgn, &mut r); FrameRect(h, &r, brush) }
    fn SelectClipRgn(h: usize, rgn: usize) -> i32 {
        st(|s| { let r = s.region(rgn).cloned(); s.dcs.get_mut(h).map_or(0, |d| { let k = r.as_ref().map_or(2, Region::kind); d.a.clip = r; k }) })
    }
    fn ExtSelectClipRgn(h: usize, rgn: usize, how: i32) -> i32 {
        if how == 5 {
            return SelectClipRgn(h, rgn);
        }
        let r = st(|s| s.region(rgn).cloned()).unwrap_or_default();
        clip(h, |c| match how { 1 => *c = c.and(&r), 4 => c.less(&r), 2 => r.0.iter().for_each(|x| c.add(*x)), _ => {} })
    }
    fn IntersectClipRect(h: usize, l: i32, t: i32, r: i32, b: i32) -> i32 {
        let q = st(|s| s.dcs.get(h).map_or(Rect::default(), |d| d.r(l, t, r, b)));
        clip(h, |c| c.clip(&q))
    }
    fn ExcludeClipRect(h: usize, l: i32, t: i32, r: i32, b: i32) -> i32 {
        let q = st(|s| s.dcs.get(h).map_or(Rect::default(), |d| d.r(l, t, r, b)));
        clip(h, |c| c.sub(&q))
    }
    fn OffsetClipRgn(h: usize, x: i32, y: i32) -> i32 { clip(h, |c| c.shift(x, y)) }
    fn GetClipBox(h: usize, to: *mut Rect) -> i32 {
        st(|s| {
            let Some(j) = s.job(h) else { return 0 };
            let Some(d) = s.dcs.get(h) else { return 0 };
            let b = j.clip.bounds().at(-j.org.0, -j.org.1);
            let (a, c) = (d.back(b.l, b.t), d.back(b.r, b.b));
            *to = Rect::new(a.0, a.1, c.0, c.1);
            j.clip.kind()
        })
    }
    fn GetClipRgn(h: usize, to: usize) -> i32 {
        st(|s| {
            let Some(c) = s.dcs.get(h).map(|d| d.a.clip.clone()) else { return -1 };
            match (c, s.gdi.get_mut(to)) { (Some(c), Some(Gdi::Region(r))) => { *r = c; 1 } _ => 0 }
        })
    }
    fn PtVisible(h: usize, x: i32, y: i32) -> i32 {
        st(|s| { let Some(j) = s.job(h) else { return 0 }; let p = s.dcs.get(h).map_or((0, 0), |d| d.p(x, y)); j.clip.has(p.0 + j.org.0, p.1 + j.org.1) as i32 })
    }
    fn RectVisible(h: usize, r: *const Rect) -> i32 {
        st(|s| { let Some(j) = s.job(h) else { return 0 }; let q = s.dcs.get(h).map_or(Rect::default(), |d| d.r((*r).l, (*r).t, (*r).r, (*r).b)).at(j.org.0, j.org.1); j.clip.0.iter().any(|c| !c.and(&q).empty()) as i32 })
    }
}

/// Cornice larga `w`, dentro `r`.
pub fn frame(p: &Pen, r: Rect, w: i32, i: &Ink) {
    if w > 0 && !r.empty() {
        let mut g = Region::of(r);
        g.sub(&r.grow(-w, -w));
        g.0.iter().for_each(|r| p.fill(*r, i));
    }
}

/// Cambia la zona che il programma si è dato; senza, è tutto quello che c'è.
fn clip(h: usize, f: impl FnOnce(&mut Region)) -> i32 {
    st(|s| {
        s.dcs.get_mut(h).map_or(0, |d| {
            let mut c = d.a.clip.take().unwrap_or_else(|| Region::of(Rect::new(-(1 << 15), -(1 << 15), 1 << 15, 1 << 15)));
            f(&mut c);
            let k = c.kind();
            d.a.clip = Some(c);
            k
        })
    })
}

unsafe fn origin(h: usize, x: i32, y: i32, old: *mut (i32, i32), f: fn(&mut Attr) -> &mut (i32, i32)) -> i32 {
    st(|s| s.dcs.get_mut(h).map_or(0, |d| {
        let o = core::mem::replace(f(&mut d.a), (x, y));
        if !old.is_null() {
            *old = o;
        }
        1
    }))
}
/// Come `origin`, ma solo dove le misure le decide il programma (`MM_ISOTROPIC`, `MM_ANISOTROPIC`), e mai zero.
unsafe fn extent(h: usize, x: i32, y: i32, old: *mut (i32, i32), f: fn(&mut Attr) -> &mut (i32, i32)) -> i32 {
    if x == 0 || y == 0 || !st(|s| s.dcs.get(h).is_some_and(|d| d.a.mode >= 7)) {
        return 1;
    }
    let r = origin(h, x, y, old, f);
    st(|s| {
        if let Some(a) = s.dcs.get_mut(h).map(|d| &mut d.a).filter(|a| a.mode == 7) {
            // Un cerchio resta un cerchio: vince il lato più corto.
            let (kx, ky) = ((a.ve.0 as i64 * a.we.1 as i64).abs(), (a.ve.1 as i64 * a.we.0 as i64).abs());
            if kx > ky {
                a.ve.0 = (ky / (a.we.1 as i64).abs().max(1)) as i32 * a.ve.0.signum();
            } else {
                a.ve.1 = (kx / (a.we.0 as i64).abs().max(1)) as i32 * a.ve.1.signum();
            }
            (a.ve.0, a.ve.1) = (if a.ve.0 == 0 { 1 } else { a.ve.0 }, if a.ve.1 == 0 { 1 } else { a.ve.1 });
        }
    });
    r
}

/// Arco, corda (1) o spicchio (2).
unsafe fn sector(h: usize, v: [i32; 8], how: u8) -> i32 {
    st(|s| s.draw(h, |j, d| {
        let q = d.r(v[0], v[1], v[2], v[3]);
        let o = q.at(j.org.0, j.org.1);
        let f = |x: i32, y: i32| { let p = d.p(x, y); (p.0 + j.org.0, p.1 + j.org.1) };
        let mut p = arc(Rect::new(o.l, o.t, o.r - 1, o.b - 1), f(v[4], v[5]), f(v[6], v[7]));
        if how == 2 {
            p.push(((o.l + o.r) / 2, (o.t + o.b) / 2));
        }
        if d.record(&p, how > 0) { return Rect::default(); }
        if how > 0 {
            j.pen().path(&polygon(&p), &j.brush);
        }
        stroke(j, &p, how > 0);
        q.grow(1, 1)
    }))
}
