//! `gdiplus`: immagini da un file (PNG, JPEG, GIF, BMP: le legge Prisma, il motore media del sistema), e figure coi bordi
//! sfumati e la trasparenza. Ogni cosa è un indirizzo che il programma ridà, come fa Windows. Niente testo né sfumature.
use prisma::image::{bmp, jpeg, png};
use crate::draw::{ellipse, Surf};
use crate::geom::over;
use crate::raster::{path_mask, Mask, Seg};
use crate::sfnt::{Data, Matrix};
use crate::*;
use alloc::boxed::Box;

const OK: i32 = 0;
const WRONG: i32 = 2;
const NOT_IMPL: i32 = 6;
const NO_FILE: i32 = 10;
/// Formati dei punti: 0xAARRGGBB, moltiplicato per l'alfa, senza alfa, 24 bit.
const ARGB: u32 = 0x26_200A;
const PARGB: u32 = 0xE_200B;
const RGB: u32 = 0x2_2009;
const RGB24: u32 = 0x2_1808;

#[link(name = "ole32")]
extern "system" { fn CoTaskMemAlloc(n: usize) -> *mut u8; fn CoTaskMemFree(p: *mut u8); }
#[link(name = "kernel32")]
extern "system" { fn WriteFile(h: usize, b: *const u8, n: u32, got: *mut u32, o: usize) -> i32; }

/// I punti sono suoi (`own`), o del programma.
pub struct Image { s: Surf, fmt: u32, own: Vec<u32>, lock: Option<Lock> }
/// Un pezzo che il programma sta guardando in un altro formato: dove, il formato, e se poi va rimesso.
struct Lock { r: Rect, copy: Surf, fmt: u32, back: bool, _own: Vec<u32> }
/// Dove si disegna: un contesto o un'immagine, come il programma gira e sposta, e quanti punti vale la sua unità.
pub struct Graphics { dc: usize, img: *mut Image, m: Matrix, unit: f32, near: bool }
pub struct Brush(u32);
/// Colore, spessore, e i tratteggi: quanti spessori pieni, quanti vuoti, e da dove comincia.
pub struct Pen { c: u32, w: f32, dash: Vec<f32>, off: f32 }
/// I nomi dei caratteri presi da file.
type Fonts = Vec<Vec<u16>>;
#[derive(Default)]
pub struct Path { v: Vec<Seg>, at: (f32, f32), open: bool }

fn surf(px: *mut u8, w: i32, h: i32, step: isize, fmt: u32) -> Surf {
    Surf { px, w, h, step, bpp: fmt >> 8 & 255, pal: core::ptr::null(), key: None }
}
fn new(w: i32, h: i32, mut own: Vec<u32>, fmt: u32) -> Box<Image> {
    let px = own.as_mut_ptr() as *mut u8;
    Box::new(Image { s: surf(px, w, h, w as isize * 4, fmt), fmt, own, lock: None })
}
fn blank(w: i32, h: i32) -> Option<Vec<u32>> {
    let n = (w > 0 && h > 0).then(|| w as usize * h as usize).filter(|&n| n <= 1 << 26)?;
    Some(alloc::vec![0; n])
}
/// Un punto come 0xAARRGGBB, e al contrario.
unsafe fn get(s: &Surf, fmt: u32, x: i32, y: i32) -> u32 {
    let c = s.raw(x, y);
    match fmt {
        ARGB => c,
        PARGB => { let a = c >> 24; if a == 0 { 0 } else { (0..3).fold(a << 24, |o, i| o | ((c >> (8 * i) & 255) * 255 / a).min(255) << (8 * i)) } }
        _ => c | 0xFF00_0000,
    }
}
unsafe fn set(s: &Surf, fmt: u32, x: i32, y: i32, c: u32) {
    s.set(x, y, if fmt == PARGB { times(c) } else { c });
}
/// Moltiplicato per il suo alfa.
fn times(c: u32) -> u32 {
    let a = c >> 24;
    (0..3).fold(a << 24, |o, i| o | (c >> (8 * i) & 255) * a / 255 << (8 * i))
}
pub fn read(d: &[u8]) -> Option<(i32, i32, Vec<u32>)> {
    let i = prisma::image::decode(d).ok()?;
    Some((i.w as i32, i.h as i32, i.px))
}
unsafe fn image(d: &[u8], out: *mut *mut Image) -> i32 {
    let Some((w, h, px)) = read(d) else { *out = core::ptr::null_mut(); return WRONG };
    let fmt = if px.iter().any(|p| p >> 24 != 255) { ARGB } else { RGB };
    *out = Box::into_raw(new(w, h, px, fmt));
    OK
}
type Method<A> = unsafe extern "system" fn(*mut *const usize, A, u32, *mut u32) -> i32;
/// Tutto quello che c'è in un `IStream`, dall'inizio.
unsafe fn drain(s: *mut *const usize) -> Vec<u8> {
    let read: Method<*mut u8> = core::mem::transmute(*(*s).add(3));
    let seek: unsafe extern "system" fn(*mut *const usize, i64, u32, usize) -> i32 = core::mem::transmute(*(*s).add(5));
    seek(s, 0, 0, 0);
    let (mut v, mut b, mut n) = (Vec::new(), alloc::vec![0u8; 1 << 16], 0);
    while read(s, b.as_mut_ptr(), b.len() as u32, &mut n) >= 0 && n > 0 { v.extend_from_slice(&b[..n as usize]); }
    v
}
unsafe fn file(p: *const u16) -> Option<Vec<u8>> {
    let f = CreateFileW(p, 0x8000_0000, 3, 0, 3, 0, 0);
    if f == usize::MAX { return None; }
    let (mut v, mut b, mut n) = (Vec::new(), alloc::vec![0u8; 1 << 16], 0);
    while ReadFile(f, b.as_mut_ptr(), b.len() as u32, &mut n, 0) != 0 && n > 0 { v.extend_from_slice(&b[..n as usize]); }
    CloseHandle(f);
    Some(v)
}

/// I formati che si sanno scrivere: la fine del numero di chi scrive e di quella del formato, nome, file.
const KINDS: [(u8, u8, &str, &str, &str); 3] = [(0, 0xAB, "BMP", "*.BMP;*.DIB;*.RLE", "image/bmp"), (1, 0xAE, "JPEG", "*.JPG;*.JPEG;*.JPE;*.JFIF", "image/jpeg"), (6, 0xAF, "PNG", "*.PNG", "image/png")];
fn encoder(k: u8) -> [u8; 16] { [k, 0xF4, 0x7C, 0x55, 4, 0x1A, 0xD3, 0x11, 0x9A, 0x73, 0, 0, 0xF8, 0x1E, 0xF3, 0x2E] }
unsafe fn written(i: &Image, id: *const [u8; 16]) -> Option<Vec<u8>> {
    let px = (0..i.s.h).flat_map(|y| (0..i.s.w).map(move |x| (x, y))).map(|(x, y)| get(&i.s, i.fmt, x, y)).collect();
    let i = prisma::Image { w: i.s.w as u32, h: i.s.h as u32, px };
    match KINDS.iter().position(|k| encoder(k.0) == *id)? { 0 => Some(bmp::encode(&i)), 1 => jpeg::encode(&i, 90).ok(), _ => Some(png::encode(&i, 90)) }
}
/// Le schede dei formati (`ImageCodecInfo`), coi testi in fondo. Senza `out`: quanto posto serve.
unsafe fn codecs(out: *mut u8) -> usize {
    const ONE: usize = off(104, 76);
    let mut at = ONE * KINDS.len();
    for (i, k) in KINDS.iter().enumerate() {
        let format = [k.1, 0x3C, 0x6B, 0xB9, 0x28, 7, 0xD3, 0x11, 0x9D, 0x7B, 0, 0, 0xF8, 0x1E, 0xF3, 0x2E];
        let o = out.wrapping_add(ONE * i);
        if !out.is_null() { o.write_bytes(0, ONE); (o as *mut [u8; 16]).write(encoder(k.0)); (o as *mut [u8; 16]).add(1).write(format); (o.add(32 + 5 * P) as *mut [u32; 2]).write([0x1_0001, 1]); }
        for (p, t) in [(0, k.2), (2, k.2), (3, k.3), (4, k.4)] {
            let t = wide(t.as_bytes());
            if !out.is_null() { let to = out.add(at); copy(&t[..t.len() - 1], to as *mut u16, t.len()); (o.add(32 + p * P) as *mut usize).write(to as usize); }
            at += 2 * t.len();
        }
    }
    at
}

impl Graphics {
    fn p(&self, x: f32, y: f32) -> (f32, f32) { let (m, k) = (&self.m, self.unit); ((x * m[0] + y * m[2] + m[4]) * k, (x * m[1] + y * m[3] + m[5]) * k) }
    /// `f` dà il colore di ogni punto della zona `r` (già in punti di chi riceve), che si mette sopra a quello che c'è.
    unsafe fn paint(&self, r: Rect, mut f: impl FnMut(i32, i32) -> (u32, u32)) -> i32 {
        if self.dc == 0 {
            let i = &*self.img;
            let own = matches!(i.fmt, ARGB | PARGB);
            let r = r.and(&i.s.rect());
            for (x, y) in (r.t..r.b).flat_map(|y| (r.l..r.r).map(move |x| (x, y))) {
                let (c, cov) = f(x, y);
                let a = ((c >> 24) * cov + 127) / 255;
                if a == 0 { continue; }
                let d = get(&i.s, i.fmt, x, y);
                let da = (d >> 24) * (255 - a) / 255;
                set(&i.s, i.fmt, x, y, if own { (0..3).fold((a + da) << 24, |o, k| o | ((c >> (8 * k) & 255) * a + (d >> (8 * k) & 255) * da) / (a + da) << (8 * k)) } else { over(d, c, cov) });
            }
            return OK;
        }
        st(|s| s.draw(self.dc, |j, d| {
            let o = d.p(0, 0);
            let at = (j.org.0 + o.0, j.org.1 + o.1);
            for c in &j.clip.0 {
                let q = c.and(&r.at(at.0, at.1));
                for (x, y) in (q.t..q.b).flat_map(|y| (q.l..q.r).map(move |x| (x, y))) {
                    let (c, cov) = f(x - at.0, y - at.1);
                    if c >> 24 != 0 && cov != 0 { j.s.set(x, y, over(j.s.get(x, y), c, cov) & 0xFF_FFFF); }
                }
            }
            r.at(o.0, o.1)
        }));
        OK
    }
    unsafe fn mask(&self, m: Option<Mask>, c: u32) -> i32 {
        let Some(m) = m else { return OK };
        self.paint(Rect::size(m.w, m.h).at(m.ox, m.oy), |x, y| (c, m.a[((y - m.oy) * m.w + x - m.ox) as usize] as u32))
    }
    unsafe fn fill(&self, v: &[Seg], c: u32) -> i32 {
        let q = |x, y| self.p(x, y);
        let v: Vec<Seg> = v.iter().map(|s| match *s {
            Seg::M(x, y) => { let p = q(x, y); Seg::M(p.0, p.1) }
            Seg::L(x, y) => { let p = q(x, y); Seg::L(p.0, p.1) }
            Seg::Q(a, b, x, y) => { let (a, p) = (q(a, b), q(x, y)); Seg::Q(a.0, a.1, p.0, p.1) }
            Seg::C(a, b, c, d, x, y) => { let (a, c, p) = (q(a, b), q(c, d), q(x, y)); Seg::C(a.0, a.1, c.0, c.1, p.0, p.1) }
            Seg::Z => Seg::Z,
        }).collect();
        self.mask(path_mask(&v, 1.0, 1.0, 0.0, 0.0), c)
    }
    /// Il contorno: una striscia per ogni tratto, tutte girate dallo stesso verso, in una figura sola. I punti interi stanno
    /// in mezzo ai nostri.
    unsafe fn stroke(&self, v: &[Seg], pen: &Pen) -> i32 {
        let m = &self.m;
        let w = (pen.w * self.unit * libm::sqrtf((m[0] * m[3] - m[1] * m[2]).abs())).max(1.0) / 2.0;
        let (mut out, mut at, mut from) = (Vec::new(), (0.0, 0.0), (0.0, 0.0));
        let mut solid = |a: (f32, f32), b: (f32, f32)| {
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let n = libm::sqrtf(dx * dx + dy * dy);
            if n < 1e-3 { return; }
            let (x, y) = (dx / n * w, dy / n * w);
            out.extend([Seg::M(a.0 - y, a.1 + x), Seg::L(b.0 - y, b.1 + x), Seg::L(b.0 + y, b.1 - x), Seg::L(a.0 + y, a.1 - x), Seg::Z]);
            // Le giunture larghe sono tonde.
            if w > 1.0 { out.extend(turned(ellipse(b.0 - w, b.1 - w, b.0 + w, b.1 + w))); }
        };
        // Il tratteggio: quale pezzo, e quanto ne resta.
        let len = |i: usize| (pen.dash[i % pen.dash.len()] * 2.0 * w).max(0.1);
        let start = || {
            let (mut i, mut left) = (0, pen.off * 2.0 * w);
            while !pen.dash.is_empty() && i < 64 && left >= len(i) { left -= len(i); i += 1; }
            (i, if pen.dash.is_empty() { 0.0 } else { len(i) - left })
        };
        let mut now = start();
        let mut line = |a: (f32, f32), b: (f32, f32)| {
            if pen.dash.is_empty() { return solid(a, b); }
            let n = libm::sqrtf((b.0 - a.0) * (b.0 - a.0) + (b.1 - a.1) * (b.1 - a.1));
            let at = |d: f32| (a.0 + (b.0 - a.0) * d / n, a.1 + (b.1 - a.1) * d / n);
            let mut d = 0.0;
            while d < n {
                let e = (d + now.1).min(n);
                if now.0 % 2 == 0 { solid(at(d), at(e)); }
                now.1 -= e - d;
                if now.1 <= 1e-3 { now = (now.0 + 1, len(now.0 + 1)); }
                d = e;
            }
        };
        for s in v {
            let q = |x: f32, y: f32| { let p = self.p(x, y); (p.0 + 0.5, p.1 + 0.5) };
            match *s {
                Seg::M(x, y) => (at, from) = (q(x, y), q(x, y)),
                Seg::L(x, y) => { let b = q(x, y); line(at, b); at = b; }
                Seg::Q(..) => {}
                Seg::C(a, b, c, d, x, y) => {
                    let (p0, p1, p2, p3) = (at, q(a, b), q(c, d), q(x, y));
                    for i in 1..=24 {
                        let (t, u) = (i as f32 / 24.0, 1.0 - i as f32 / 24.0);
                        let f = |a: f32, b: f32, c: f32, d: f32| u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d;
                        let b = (f(p0.0, p1.0, p2.0, p3.0), f(p0.1, p1.1, p2.1, p3.1));
                        line(at, b);
                        at = b;
                    }
                }
                Seg::Z => { line(at, from); at = from; }
            }
        }
        self.mask(path_mask(&out, 1.0, 1.0, 0.0, 0.0), pen.c)
    }
    /// Un pezzo di immagine in un rettangolo.
    unsafe fn image(&self, i: *const Image, d: [f32; 4], s: [f32; 4]) -> i32 { self.lean(i, [(d[0], d[1]), (d[0] + d[2], d[1]), (d[0], d[1] + d[3])], s) }
    /// Un pezzo di immagine, dati gli angoli dove vanno il primo punto, la fine della prima riga e l'inizio dell'ultima: rimpicciolendo
    /// la media, ingrandendo le sfumature fra i punti.
    unsafe fn lean(&self, i: *const Image, to: [(f32, f32); 3], s: [f32; 4]) -> i32 {
        if i.is_null() { return WRONG; }
        let i = &*i;
        let mut c = to.map(|p| self.p(p.0, p.1));
        // Diritta: gli angoli su punti interi.
        let straight = (c[0].1 - c[1].1).abs() < 0.01 && (c[0].0 - c[2].0).abs() < 0.01;
        if straight { c = c.map(|p| (libm::roundf(p.0), libm::roundf(p.1))); }
        let (o, e, g) = (c[0], (c[1].0 - c[0].0, c[1].1 - c[0].1), (c[2].0 - c[0].0, c[2].1 - c[0].1));
        let det = e.0 * g.1 - e.1 * g.0;
        if det == 0.0 { return WRONG; }
        // Da un punto di chi riceve a uno dell'immagine.
        let (a, b, cc, dd) = (s[2] * g.1 / det, -s[3] * e.1 / det, -s[2] * g.0 / det, s[3] * e.0 / det);
        let (kx, ky) = (a.abs() + cc.abs(), b.abs() + dd.abs());
        let ends = |f: fn(&(f32, f32)) -> f32| { let v = [f(&o), f(&c[1]), f(&c[2]), f(&(c[1].0 + g.0, c[1].1 + g.1))]; (libm::floorf(v.iter().copied().fold(f32::MAX, f32::min)) as i32, libm::ceilf(v.iter().copied().fold(f32::MIN, f32::max)) as i32) };
        let (h, v) = (ends(|p| p.0), ends(|p| p.1));
        let r = Rect::new(h.0, v.0, h.1, v.1);
        let area = i.s.rect();
        let px = |x: i32, y: i32| times(get(&i.s, i.fmt, x.clamp(0, area.r - 1), y.clamp(0, area.b - 1)));
        let plain = self.near || kx == 1.0 && ky == 1.0;
        self.paint(r, |x, y| {
            let (dx, dy) = (x as f32 - o.0, y as f32 - o.1);
            // L'angolo in alto a sinistra di quello che copre.
            let (u, v) = (s[0] + dx * a + dy * cc + (a + cc - kx) / 2.0, s[1] + dx * b + dy * dd + (b + dd - ky) / 2.0);
            if !straight && !((s[0]..s[0] + s[2]).contains(&(u + kx / 2.0)) && (s[1]..s[1] + s[3]).contains(&(v + ky / 2.0))) { return (0, 0); }
            if plain {
                let (x, y) = ((u + kx / 2.0) as i32, (v + ky / 2.0) as i32);
                return if area.has(x, y) { (get(&i.s, i.fmt, x, y), 255) } else { (0, 0) };
            }
            let (mut c, mut n) = ([0.0f32; 4], 0.0);
            let mut add = |p: u32, w: f32| { (0..4).for_each(|k| c[k] += (p >> (8 * k) & 255) as f32 * w); n += w };
            if kx > 1.0 || ky > 1.0 {
                for y in v as i32..=(v + ky - 0.01).max(v) as i32 { for x in u as i32..=(u + kx - 0.01).max(u) as i32 { add(px(x, y), 1.0); } }
            } else {
                let (u, v) = (u + kx / 2.0 - 0.5, v + ky / 2.0 - 0.5);
                let (x, y) = (libm::floorf(u), libm::floorf(v));
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] { add(px(x as i32 + dx, y as i32 + dy), (1.0 - (u - x - dx as f32).abs()) * (1.0 - (v - y - dy as f32).abs())); }
            }
            let a = (c[3] / n) as u32;
            if a == 0 { return (0, 0); }
            ((0..3).fold(a << 24, |o, k| o | ((c[k] / n * 255.0 / a as f32) as u32).min(255) << (8 * k)), 255)
        })
    }
}
/// La stessa figura percorsa al contrario.
fn turned(v: Vec<Seg>) -> Vec<Seg> {
    let ends: Vec<(f32, f32)> = v.iter().filter_map(|s| match *s { Seg::M(x, y) | Seg::L(x, y) | Seg::C(_, _, _, _, x, y) => Some((x, y)), _ => None }).collect();
    let mut o = Vec::from([ends.last().map_or(Seg::Z, |p| Seg::M(p.0, p.1))]);
    for (s, e) in v.iter().skip(1).zip(&ends).rev() {
        o.push(match *s { Seg::C(a, b, c, d, ..) => Seg::C(c, d, a, b, e.0, e.1), _ => Seg::L(e.0, e.1) });
    }
    o.push(Seg::Z);
    o
}
/// Un arco di ellisse da `from` per `sweep` gradi, a pezzi di un quarto al massimo.
fn arc(r: [f32; 4], from: f32, sweep: f32) -> Vec<Seg> {
    let (rx, ry) = (r[2] / 2.0, r[3] / 2.0);
    let n = libm::ceilf(sweep.abs() / 90.0).clamp(1.0, 8.0);
    let (d, from) = ((sweep / n).to_radians(), from.to_radians());
    let k = 4.0 / 3.0 * libm::tanf(d / 4.0);
    let p = |a: f32, k: f32| { let (s, c) = (libm::sinf(a), libm::cosf(a)); (r[0] + rx + rx * (c - k * s), r[1] + ry + ry * (s + k * c)) };
    let s = p(from, 0.0);
    let mut v = Vec::from([Seg::M(s.0, s.1)]);
    for i in 0..n as i32 {
        let (a, b) = (from + d * i as f32, from + d * (i + 1) as f32);
        let (c1, c2, e) = (p(a, k), p(b, -k), p(b, 0.0));
        v.push(Seg::C(c1.0, c1.1, c2.0, c2.1, e.0, e.1));
    }
    v
}
impl Path {
    /// Attacca un pezzo: se la figura è aperta una linea ci arriva.
    fn join(&mut self, v: &[Seg]) {
        for s in v {
            self.v.push(match *s { Seg::M(x, y) if self.open => Seg::L(x, y), s => s });
            self.open = true;
        }
    }
}
fn rect(r: [f32; 4]) -> [Seg; 5] {
    let [x, y, w, h] = r;
    [Seg::M(x, y), Seg::L(x + w, y), Seg::L(x + w, y + h), Seg::L(x, y + h), Seg::Z]
}
fn all(i: *const Image) -> [f32; 4] {
    // SAFETY: chi chiama ha guardato che c'è.
    unsafe { if i.is_null() { [0.0; 4] } else { [0.0, 0.0, (*i).s.w as f32, (*i).s.h as f32] } }
}
const STILL: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
fn printer(dc: usize) -> bool { st(|s| s.dcs.get(dc).is_some_and(|d| d.paper.is_some())) }
fn dpi(dc: usize) -> f32 { if printer(dc) { print::DPI as f32 } else { 96.0 } }
unsafe fn graphics(dc: usize, img: *mut Image, out: *mut *mut Graphics) -> i32 {
    // Sulla carta l'unità è un centesimo di pollice.
    let unit = if printer(dc) { dpi(dc) / 100.0 } else { 1.0 };
    *out = Box::into_raw(Box::new(Graphics { dc, img, m: STILL, unit, near: false }));
    OK
}
unsafe fn free<T>(p: *mut T) -> i32 { if p.is_null() { return WRONG; } drop(Box::from_raw(p)); OK }
const fn f(v: i32) -> f32 { v as f32 }

w! {
    fn GdiplusStartup(t: *mut usize, _i: usize, _o: usize) -> i32 { *t = 1; OK }
    fn GdiplusShutdown(_t: usize) {}
    fn GdipAlloc(n: usize) -> *mut u8 { CoTaskMemAlloc(n) }
    fn GdipFree(p: *mut u8) { CoTaskMemFree(p) }

    // ---- Immagini ----
    fn GdipCreateBitmapFromStream(s: *mut *const usize, o: *mut *mut Image) -> i32 { if s.is_null() { return WRONG; } image(&drain(s), o) }
    fn GdipCreateBitmapFromStreamICM(s: *mut *const usize, o: *mut *mut Image) -> i32 { GdipCreateBitmapFromStream(s, o) }
    fn GdipLoadImageFromStream(s: *mut *const usize, o: *mut *mut Image) -> i32 { GdipCreateBitmapFromStream(s, o) }
    fn GdipLoadImageFromStreamICM(s: *mut *const usize, o: *mut *mut Image) -> i32 { GdipCreateBitmapFromStream(s, o) }
    fn GdipCreateBitmapFromFile(p: *const u16, o: *mut *mut Image) -> i32 { match file(p) { Some(v) => image(&v, o), None => { *o = core::ptr::null_mut(); NO_FILE } } }
    fn GdipCreateBitmapFromFileICM(p: *const u16, o: *mut *mut Image) -> i32 { GdipCreateBitmapFromFile(p, o) }
    fn GdipLoadImageFromFile(p: *const u16, o: *mut *mut Image) -> i32 { GdipCreateBitmapFromFile(p, o) }
    fn GdipLoadImageFromFileICM(p: *const u16, o: *mut *mut Image) -> i32 { GdipCreateBitmapFromFile(p, o) }
    fn GdipCreateMetafileFromFile(_p: *const u16, o: *mut usize) -> i32 { *o = 0; NOT_IMPL }
    /// Vuota, o su memoria del programma.
    fn GdipCreateBitmapFromScan0(w: i32, h: i32, step: i32, fmt: u32, px: *mut u8, o: *mut *mut Image) -> i32 {
        *o = core::ptr::null_mut();
        if !matches!(fmt, ARGB | PARGB | RGB | RGB24) { return NOT_IMPL; }
        let Some(own) = blank(w, h) else { return WRONG };
        *o = Box::into_raw(if px.is_null() { new(w, h, own, fmt) } else { Box::new(Image { s: surf(px, w, h, step as isize, fmt), fmt, own: Vec::new(), lock: None }) });
        OK
    }
    fn GdipCreateBitmapFromHBITMAP(b: usize, _pal: usize, o: *mut *mut Image) -> i32 {
        let v = st(|s| s.bitmap(b).map(|b| { let s = b.surf(); (s.w, s.h, (0..s.h).flat_map(|y| (0..s.w).map(move |x| (x, y))).map(|(x, y)| s.get(x, y)).collect()) }));
        let Some((w, h, px)) = v else { *o = core::ptr::null_mut(); return WRONG };
        *o = Box::into_raw(new(w, h, px, RGB));
        OK
    }
    fn GdipCreateHBITMAPFromBitmap(i: *const Image, o: *mut usize, back: u32) -> i32 {
        if i.is_null() { return WRONG; }
        let (i, mut px) = (&*i, core::ptr::null_mut());
        *o = dc::CreateDIBSection(0, [40, i.s.w, i.s.h, 0x20_0001, 0, 0, 0, 0, 0, 0].as_ptr() as *const u8, 0, &mut px, 0, 0);
        if *o == 0 { return WRONG; }
        let to = px as *mut u32;
        for (x, y) in (0..i.s.h).flat_map(|y| (0..i.s.w).map(move |x| (x, y))) {
            let c = get(&i.s, i.fmt, x, y);
            to.add(((i.s.h - 1 - y) * i.s.w + x) as usize).write(if back >> 24 == 0 { times(c) } else { over(back, c, 255) });
        }
        OK
    }
    fn GdipCloneImage(i: *const Image, o: *mut *mut Image) -> i32 {
        if i.is_null() { return WRONG; }
        let i = &*i;
        let px = (0..i.s.h).flat_map(|y| (0..i.s.w).map(move |x| (x, y))).map(|(x, y)| get(&i.s, i.fmt, x, y)).collect();
        *o = Box::into_raw(new(i.s.w, i.s.h, px, if matches!(i.fmt, ARGB | PARGB) { ARGB } else { RGB }));
        OK
    }
    fn GdipDisposeImage(i: *mut Image) -> i32 { free(i) }
    fn GdipGetImageWidth(i: *const Image, o: *mut u32) -> i32 { *o = all(i)[2] as u32; OK }
    fn GdipGetImageHeight(i: *const Image, o: *mut u32) -> i32 { *o = all(i)[3] as u32; OK }
    fn GdipGetImagePixelFormat(i: *const Image, o: *mut u32) -> i32 { *o = if i.is_null() { 0 } else { (*i).fmt }; OK }
    fn GdipGetImagePaletteSize(_i: usize, o: *mut i32) -> i32 { *o = 8; OK }
    fn GdipGetImagePalette(_i: usize, o: *mut u64, _n: i32) -> i32 { *o = 0; OK }
    fn GdipGetImageGraphicsContext(i: *mut Image, o: *mut *mut Graphics) -> i32 { if i.is_null() { return WRONG; } graphics(0, i, o) }
    fn GdipBitmapGetPixel(i: *const Image, x: i32, y: i32, o: *mut u32) -> i32 { if i.is_null() || !(*i).s.rect().has(x, y) { return WRONG; } *o = get(&(*i).s, (*i).fmt, x, y); OK }
    fn GdipBitmapSetPixel(i: *const Image, x: i32, y: i32, c: u32) -> i32 { if i.is_null() || !(*i).s.rect().has(x, y) { return WRONG; } set(&(*i).s, (*i).fmt, x, y, c); OK }
    /// `BitmapData`: larga, alta, passo, formato, punti. Nello stesso formato sono quelli veri.
    fn GdipBitmapLockBits(i: *mut Image, r: *const [i32; 4], how: u32, fmt: u32, o: *mut C6<u32, u32, i32, u32, *mut u8, usize>) -> i32 {
        if i.is_null() || (*i).lock.is_some() { return WRONG; }
        let i = &mut *i;
        let r = if r.is_null() { i.s.rect() } else { let r = *r; Rect::size(r[2], r[3]).at(r[0], r[1]) };
        if r.empty() || r.and(&i.s.rect()) != r { return WRONG; }
        let own = how & 4 != 0;
        if !matches!(fmt, ARGB | PARGB | RGB | RGB24) { return NOT_IMPL; }
        let mut keep = Vec::new();
        let copy = if fmt == i.fmt && !own {
            Surf { px: i.s.px.offset(r.t as isize * i.s.step + r.l as isize * i.s.bpp as isize / 8), w: r.w(), h: r.h(), ..i.s }
        } else if own { surf((*o).4, r.w(), r.h(), (*o).2 as isize, fmt) } else {
            let Some(v) = blank(r.w(), r.h()) else { return WRONG };
            keep = v;
            surf(keep.as_mut_ptr() as *mut u8, r.w(), r.h(), r.w() as isize * 4, fmt)
        };
        let same = fmt == i.fmt && !own;
        if !same && how & 1 != 0 { for (x, y) in (0..r.h()).flat_map(|y| (0..r.w()).map(move |x| (x, y))) { set(&copy, fmt, x, y, get(&i.s, i.fmt, x + r.l, y + r.t)); } }
        ((*o).0, (*o).1, (*o).2, (*o).3, (*o).4) = (r.w() as u32, r.h() as u32, copy.step as i32, fmt, copy.px);
        i.lock = Some(Lock { r, copy, fmt, back: !same && how & 2 != 0, _own: keep });
        OK
    }
    fn GdipBitmapUnlockBits(i: *mut Image, _d: usize) -> i32 {
        if i.is_null() { return WRONG; }
        let Some(l) = (*i).lock.take() else { return WRONG };
        if l.back { for (x, y) in (0..l.r.h()).flat_map(|y| (0..l.r.w()).map(move |x| (x, y))) { set(&(*i).s, (*i).fmt, x + l.r.l, y + l.r.t, get(&l.copy, l.fmt, x, y)); } }
        OK
    }
    fn GdipGetImageEncodersSize(n: *mut u32, size: *mut u32) -> i32 { *n = KINDS.len() as u32; *size = codecs(core::ptr::null_mut()) as u32; OK }
    fn GdipGetImageEncoders(_n: u32, size: u32, o: *mut u8) -> i32 { if (size as usize) < codecs(core::ptr::null_mut()) { return WRONG; } codecs(o); OK }
    fn GdipGetImageDecodersSize(n: *mut u32, size: *mut u32) -> i32 { GdipGetImageEncodersSize(n, size) }
    fn GdipGetImageDecoders(n: u32, size: u32, o: *mut u8) -> i32 { GdipGetImageEncoders(n, size, o) }
    fn GdipSaveImageToStream(i: *const Image, s: *mut *const usize, id: *const [u8; 16], _p: usize) -> i32 {
        let Some(v) = i.as_ref().and_then(|i| written(i, id)) else { return NOT_IMPL };
        let write: Method<*const u8> = core::mem::transmute(*(*s).add(4));
        let mut n = 0;
        if write(s, v.as_ptr(), v.len() as u32, &mut n) < 0 { 7 } else { OK }
    }
    fn GdipSaveImageToFile(i: *const Image, p: *const u16, id: *const [u8; 16], _p: usize) -> i32 {
        let Some(v) = i.as_ref().and_then(|i| written(i, id)) else { return NOT_IMPL };
        let h = CreateFileW(p, 0x4000_0000, 0, 0, 2, 0, 0);
        if h == usize::MAX { return 7; }
        let mut n = 0;
        let ok = WriteFile(h, v.as_ptr(), v.len() as u32, &mut n, 0);
        CloseHandle(h);
        if ok != 0 { OK } else { 7 }
    }

    // ---- Dove si disegna ----
    fn GdipCreateFromHDC(d: usize, o: *mut *mut Graphics) -> i32 { graphics(d, core::ptr::null_mut(), o) }
    fn GdipDeleteGraphics(g: *mut Graphics) -> i32 { free(g) }
    fn GdipSetSmoothingMode(_g: usize, _m: i32) -> i32 { OK }
    fn GdipSetPixelOffsetMode(_g: usize, _m: i32) -> i32 { OK }
    fn GdipSetCompositingMode(_g: usize, _m: i32) -> i32 { OK }
    fn GdipSetCompositingQuality(_g: usize, _m: i32) -> i32 { OK }
    fn GdipSetInterpolationMode(g: *mut Graphics, m: i32) -> i32 { (*g).near = m == 5; OK }
    fn GdipScaleWorldTransform(g: *mut Graphics, x: f32, y: f32, after: i32) -> i32 { let m = &mut (*g).m; let k = if after != 0 { [x, y, x, y, x, y] } else { [x, x, y, y, 1.0, 1.0] }; (0..6).for_each(|i| m[i] *= k[i]); OK }
    fn GdipTranslateWorldTransform(g: *mut Graphics, x: f32, y: f32, after: i32) -> i32 { let m = &mut (*g).m; let d = if after != 0 { (x, y) } else { (x * m[0] + y * m[2], x * m[1] + y * m[3]) }; m[4] += d.0; m[5] += d.1; OK }
    fn GdipResetWorldTransform(g: *mut Graphics) -> i32 { (*g).m = STILL; OK }
    fn GdipSetWorldTransform(g: *mut Graphics, m: *const Matrix) -> i32 { (*g).m = *m; OK }
    fn GdipCreateMatrix(o: *mut *mut Matrix) -> i32 { *o = Box::into_raw(Box::new(STILL)); OK }
    fn GdipDeleteMatrix(m: *mut Matrix) -> i32 { free(m) }
    fn GdipSetMatrixElements(m: *mut Matrix, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) -> i32 { *m = [a, b, c, d, x, y]; OK }
    fn GdipGetDpiX(g: *const Graphics, o: *mut f32) -> i32 { *o = dpi((*g).dc); OK }
    fn GdipGetDpiY(g: *const Graphics, o: *mut f32) -> i32 { GdipGetDpiX(g, o) }
    fn GdipGetDC(g: *const Graphics, o: *mut usize) -> i32 { *o = (*g).dc; if *o == 0 { NOT_IMPL } else { OK } }
    fn GdipReleaseDC(_g: usize, _d: usize) -> i32 { OK }
    fn GdipGraphicsClear(g: *mut Graphics, c: u32) -> i32 {
        if (*g).dc != 0 { return (*g).paint(Rect::new(-1 << 14, -1 << 14, 1 << 14, 1 << 14), |_, _| (c | 0xFF00_0000, 255)); }
        let i = &*(*g).img;
        (0..i.s.h).for_each(|y| (0..i.s.w).for_each(|x| set(&i.s, i.fmt, x, y, c)));
        OK
    }
    fn GdipDrawImageI(g: *mut Graphics, i: *const Image, x: i32, y: i32) -> i32 { let a = all(i); (*g).image(i, [f(x), f(y), a[2], a[3]], a) }
    fn GdipDrawImage(g: *mut Graphics, i: *const Image, x: f32, y: f32) -> i32 { let a = all(i); (*g).image(i, [x, y, a[2], a[3]], a) }
    fn GdipDrawImageRectI(g: *mut Graphics, i: *const Image, x: i32, y: i32, w: i32, h: i32) -> i32 { (*g).image(i, [x, y, w, h].map(f), all(i)) }
    fn GdipDrawImageRect(g: *mut Graphics, i: *const Image, x: f32, y: f32, w: f32, h: f32) -> i32 { (*g).image(i, [x, y, w, h], all(i)) }
    fn GdipDrawImageRectRectI(g: *mut Graphics, i: *const Image, x: i32, y: i32, w: i32, h: i32, sx: i32, sy: i32, sw: i32, sh: i32, _u: i32, _a: usize, _c: usize, _d: usize) -> i32 { (*g).image(i, [x, y, w, h].map(f), [sx, sy, sw, sh].map(f)) }

    // ---- Penne, pennelli, figure ----
    fn GdipCreateSolidFill(c: u32, o: *mut *mut Brush) -> i32 { *o = Box::into_raw(Box::new(Brush(c))); OK }
    fn GdipCloneBrush(b: *const Brush, o: *mut *mut Brush) -> i32 { GdipCreateSolidFill((*b).0, o) }
    fn GdipSetSolidFillColor(b: *mut Brush, c: u32) -> i32 { (*b).0 = c; OK }
    fn GdipDeleteBrush(b: *mut Brush) -> i32 { free(b) }
    fn GdipCreatePen1(c: u32, w: f32, _u: i32, o: *mut *mut Pen) -> i32 { *o = Box::into_raw(Box::new(Pen { c, w, dash: Vec::new(), off: 0.0 })); OK }
    fn GdipDeletePen(p: *mut Pen) -> i32 { free(p) }
    fn GdipCreatePath(_m: i32, o: *mut *mut Path) -> i32 { *o = Box::into_raw(Box::new(Path::default())); OK }
    fn GdipDeletePath(p: *mut Path) -> i32 { free(p) }
    fn GdipStartPathFigure(p: *mut Path) -> i32 { (*p).open = false; OK }
    fn GdipClosePathFigure(p: *mut Path) -> i32 { if (*p).open { (*p).v.push(Seg::Z); (*p).open = false; } OK }
    fn GdipAddPathLineI(p: *mut Path, a: i32, b: i32, c: i32, d: i32) -> i32 { (*p).join(&[Seg::M(f(a), f(b)), Seg::L(f(c), f(d))]); OK }
    fn GdipAddPathBezierI(p: *mut Path, a: i32, b: i32, c: i32, d: i32, e: i32, g: i32, x: i32, y: i32) -> i32 { (*p).join(&[Seg::M(f(a), f(b)), Seg::C(f(c), f(d), f(e), f(g), f(x), f(y))]); OK }
    fn GdipAddPathArcI(p: *mut Path, x: i32, y: i32, w: i32, h: i32, from: f32, sweep: f32) -> i32 { (*p).join(&arc([x, y, w, h].map(f), from, sweep)); OK }
    fn GdipAddPathRectangleI(p: *mut Path, x: i32, y: i32, w: i32, h: i32) -> i32 { (*p).v.extend(rect([x, y, w, h].map(f))); (*p).open = false; OK }
    fn GdipAddPathEllipseI(p: *mut Path, x: i32, y: i32, w: i32, h: i32) -> i32 { (*p).v.extend(ellipse(f(x), f(y), f(x + w), f(y + h))); (*p).open = false; OK }
    fn GdipFillPath(g: *mut Graphics, b: *const Brush, p: *const Path) -> i32 { (*g).fill(&(*p).v, (*b).0) }
    fn GdipDrawPath(g: *mut Graphics, k: *const Pen, p: *const Path) -> i32 { (*g).stroke(&(*p).v, &*k) }
    fn GdipDrawLineI(g: *mut Graphics, k: *const Pen, a: i32, b: i32, c: i32, d: i32) -> i32 { (*g).stroke(&[Seg::M(f(a), f(b)), Seg::L(f(c), f(d))], &*k) }
    fn GdipDrawLinesI(g: *mut Graphics, k: *const Pen, p: *const (i32, i32), n: i32) -> i32 {
        let v: Vec<Seg> = (0..n.max(0) as usize).map(|i| { let q = *p.add(i); if i == 0 { Seg::M(f(q.0), f(q.1)) } else { Seg::L(f(q.0), f(q.1)) } }).collect();
        (*g).stroke(&v, &*k)
    }
    fn GdipDrawBezierI(g: *mut Graphics, k: *const Pen, a: i32, b: i32, c: i32, d: i32, e: i32, h: i32, x: i32, y: i32) -> i32 { (*g).stroke(&[Seg::M(f(a), f(b)), Seg::C(f(c), f(d), f(e), f(h), f(x), f(y))], &*k) }
    fn GdipSetPenStartCap(_p: usize, _c: i32) -> i32 { OK }
    fn GdipSetPenEndCap(_p: usize, _c: i32) -> i32 { OK }
    fn GdipSetPenLineJoin(_p: usize, _j: i32) -> i32 { OK }
    fn GdipAddPathLine(p: *mut Path, a: f32, b: f32, c: f32, d: f32) -> i32 { (*p).join(&[Seg::M(a, b), Seg::L(c, d)]); OK }
    fn GdipAddPathArc(p: *mut Path, x: f32, y: f32, w: f32, h: f32, from: f32, sweep: f32) -> i32 { (*p).join(&arc([x, y, w, h], from, sweep)); OK }
    fn GdipDrawLine(g: *mut Graphics, k: *const Pen, a: f32, b: f32, c: f32, d: f32) -> i32 { (*g).stroke(&[Seg::M(a, b), Seg::L(c, d)], &*k) }
    fn GdipFillPolygon(g: *mut Graphics, b: *const Brush, p: *const (f32, f32), n: i32, _m: i32) -> i32 {
        let mut v: Vec<Seg> = (0..n as usize).map(|i| { let (x, y) = *p.add(i); if i == 0 { Seg::M(x, y) } else { Seg::L(x, y) } }).collect();
        v.push(Seg::Z);
        (*g).fill(&v, (*b).0)
    }
    fn GdipFillRectangle(g: *mut Graphics, b: *const Brush, x: f32, y: f32, w: f32, h: f32) -> i32 { (*g).fill(&rect([x, y, w, h]), (*b).0) }
    fn GdipDrawRectangle(g: *mut Graphics, k: *const Pen, x: f32, y: f32, w: f32, h: f32) -> i32 { (*g).stroke(&rect([x, y, w, h]), &*k) }
    fn GdipFillEllipse(g: *mut Graphics, b: *const Brush, x: f32, y: f32, w: f32, h: f32) -> i32 { (*g).fill(&ellipse(x, y, x + w, y + h), (*b).0) }
    fn GdipDrawEllipse(g: *mut Graphics, k: *const Pen, x: f32, y: f32, w: f32, h: f32) -> i32 { (*g).stroke(&ellipse(x, y, x + w, y + h), &*k) }
    fn GdipFillRectangleI(g: *mut Graphics, b: *const Brush, x: i32, y: i32, w: i32, h: i32) -> i32 { (*g).fill(&rect([x, y, w, h].map(f)), (*b).0) }
    fn GdipDrawRectangleI(g: *mut Graphics, k: *const Pen, x: i32, y: i32, w: i32, h: i32) -> i32 { (*g).stroke(&rect([x, y, w, h].map(f)), &*k) }
    fn GdipFillEllipseI(g: *mut Graphics, b: *const Brush, x: i32, y: i32, w: i32, h: i32) -> i32 { (*g).fill(&ellipse(f(x), f(y), f(x + w), f(y + h)), (*b).0) }
    fn GdipDrawEllipseI(g: *mut Graphics, k: *const Pen, x: i32, y: i32, w: i32, h: i32) -> i32 { (*g).stroke(&ellipse(f(x), f(y), f(x + w), f(y + h)), &*k) }
    fn GdipDrawImagePointsRect(g: *mut Graphics, i: *const Image, to: *const [(f32, f32); 3], n: i32, x: f32, y: f32, w: f32, h: f32, _u: i32, _a: usize, _c: usize, _d: usize) -> i32 { if n == 3 { (*g).lean(i, *to, [x, y, w, h]) } else { NOT_IMPL } }
    fn GdipCreateImageAttributes(o: *mut usize) -> i32 { *o = 1; OK }
    fn GdipDisposeImageAttributes(_a: usize) -> i32 { OK }
    fn GdipSetImageAttributesWrapMode(_a: usize, _m: i32, _c: u32, _k: i32) -> i32 { OK }
    fn GdipAddPathBezier(p: *mut Path, a: f32, b: f32, c: f32, d: f32, e: f32, g: f32, x: f32, y: f32) -> i32 { (*p).join(&[Seg::M(a, b), Seg::C(c, d, e, g, x, y)]); OK }
    fn GdipGetPointCount(p: *const Path, o: *mut i32) -> i32 { *o = (*p).v.iter().map(|s| match s { Seg::Z => 0, Seg::C(..) => 3, _ => 1 }).sum(); OK }
    fn GdipSetPenDashArray(p: *mut Pen, v: *const f32, n: i32) -> i32 { (*p).dash = core::slice::from_raw_parts(v, n as usize).to_vec(); OK }
    fn GdipSetPenDashOffset(p: *mut Pen, v: f32) -> i32 { (*p).off = v; OK }
    fn GdipSetPenDashCap197819(_p: usize, _c: i32) -> i32 { OK }
    fn GdipSetPenMiterLimit(_p: usize, _v: f32) -> i32 { OK }

    // ---- Un carattere da un file, per saperne il nome ----
    fn GdipNewPrivateFontCollection(o: *mut *mut Fonts) -> i32 { *o = Box::into_raw(Box::new(Fonts::new())); OK }
    fn GdipDeletePrivateFontCollection(o: *mut *mut Fonts) -> i32 { free(*o) }
    fn GdipPrivateAddFontFile(c: *mut Fonts, p: *const u16) -> i32 {
        let p = units(p);
        match font::look(p).and_then(|d| Data::new(d, dwrite::disk(p.to_vec()), None)?.name(1)) { Some(n) => { (*c).push(n); OK } None => NO_FILE }
    }
    fn GdipGetFontCollectionFamilyCount(c: *const Fonts, o: *mut i32) -> i32 { *o = (*c).len() as i32; OK }
    fn GdipGetFontCollectionFamilyList(c: *const Fonts, n: i32, o: *mut *const Vec<u16>, got: *mut i32) -> i32 {
        *got = (*c).iter().take(n as usize).enumerate().map(|(i, f)| *o.add(i) = f).count() as i32;
        OK
    }
    fn GdipCloneFontFamily(f: *const Vec<u16>, o: *mut *const Vec<u16>) -> i32 { *o = f; OK }
    fn GdipDeleteFontFamily(_f: usize) -> i32 { OK }
    fn GdipGetFamilyName(f: *const Vec<u16>, o: *mut [u16; 32], _lang: u32) -> i32 { *o = [0; 32]; (*f).iter().take(31).enumerate().for_each(|(i, c)| (*o)[i] = *c); OK }
}
