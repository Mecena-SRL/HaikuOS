//! Disegno del progetto: `frame(&Project, t, w, h, media)` dà il fotogramma esatto all'istante
//! `t` (trama, transizioni, Ken Burns, colore e filtri, video collegati, titoli animati);
//! `audio` mescola il suono di tutto il filmato. Le sorgenti vere arrivano da un `Media`:
//! la scrivania legge i suoi file, il server MCP e i test usano `Library`.
use super::font::{self, Ink};
use super::grade::{self, Lut};
use super::pro::{self, value};
use super::{gen, Clip, Look, Project, Title, FULL};
use alloc::{collections::BTreeMap, rc::Rc, string::String, vec, vec::Vec};
use prisma::image::ops::{self, Adjust, Preset};
use prisma::{Image, Pcm};

/// Chi fornisce le sorgenti che non sono generate.
pub trait Media {
    /// Fotogramma di `src` a `ms` (grande circa `w`×`h` se la sorgente lo permette).
    fn frame(&mut self, src: &str, ms: u32, w: u32, h: u32) -> Option<Image>;
    /// Tutto l'audio di `src`, se ne ha.
    fn audio(&mut self, src: &str) -> Option<Pcm>;
    /// Durata in ms (0 per le foto) di `src`; `None` se non esiste.
    fn info(&mut self, src: &str) -> Option<u32>;
    /// LUT 3D di un file `.cube` (le `builtin:` le fa `grade`).
    fn lut(&mut self, _name: &str) -> Option<Rc<Lut>> {
        None
    }
}

/// Le sequenze annidate (`seq:<nome>`) di un progetto, sopra le sorgenti di chi disegna.
struct Nest<'a, 'b> {
    p: &'a Project,
    m: &'a mut (dyn Media + 'b),
}
impl Media for Nest<'_, '_> {
    fn frame(&mut self, src: &str, ms: u32, w: u32, h: u32) -> Option<Image> {
        match src.strip_prefix("seq:") {
            Some(n) => Some(frame(self.p.seq(n)?, ms, w, h, self.m)),
            None => self.m.frame(src, ms, w, h),
        }
    }
    fn audio(&mut self, src: &str) -> Option<Pcm> {
        match src.strip_prefix("seq:") {
            Some(n) => Some(audio(self.p.seq(n)?, self.m)),
            None => self.m.audio(src),
        }
    }
    fn info(&mut self, src: &str) -> Option<u32> {
        match src.strip_prefix("seq:") {
            Some(n) => Some(self.p.seq(n)?.ms()),
            None => self.m.info(src),
        }
    }
    fn lut(&mut self, name: &str) -> Option<Rc<Lut>> {
        self.m.lut(name)
    }
}

/// Fotogramma di una sorgente qualsiasi, generata o no.
pub fn source(m: &mut dyn Media, src: &str, ms: u32, w: u32, h: u32) -> Option<Image> {
    if let Some(n) = src.strip_prefix("gen:") {
        gen::frame(n, ms, w, h)
    } else if let Some(n) = src.strip_prefix("shot:") {
        gen::shot(n, w, h)
    } else if src == "gap" {
        Some(Image { w: w.max(1), h: h.max(1), px: vec![0xFF00_0000; (w.max(1) * h.max(1)) as usize] })
    } else {
        m.frame(src, ms, w, h)
    }
}

/// Durata naturale di una sorgente: `Some(0)` per foto e sfondi (durata libera).
pub fn length(m: &mut dyn Media, src: &str) -> Option<u32> {
    if let Some(n) = src.strip_prefix("gen:") {
        gen::CLIPS.iter().any(|c| c.0 == n).then_some(if n == "countdown" { 5000 } else { 0 })
    } else if src == "gap" {
        Some(0)
    } else if src.starts_with("sfx:") || src.starts_with("music:") {
        sound(m, src).map(|p| (p.frames() as u64 * 1000 / p.rate.max(1) as u64) as u32)
    } else {
        m.info(src)
    }
}

/// Suono di una sorgente (file, effetto o musica generati), a `gen::RATE`.
pub fn sound(m: &mut dyn Media, src: &str) -> Option<Pcm> {
    let p = if let Some(n) = src.strip_prefix("sfx:") {
        gen::sfx(n)?
    } else if let Some(n) = src.strip_prefix("music:") {
        gen::music(n)?
    } else if src.starts_with("gen:") || src.starts_with("shot:") || src == "gap" {
        return None;
    } else {
        m.audio(src)?
    };
    if p.rate == gen::RATE || p.rate == 0 {
        Some(p)
    } else {
        prisma::audio::resample::resample(&p, gen::RATE, prisma::audio::resample::Quality::Fast).ok()
    }
}

/// Ritaglia `crop` (millesimi della sorgente) alle proporzioni dell'uscita e lo scala.
pub fn fit(src: &Image, crop: [u16; 4], w: u32, h: u32) -> Image {
    let (sw, sh) = (src.w.max(1) as f32, src.h.max(1) as f32);
    let (mut cx, mut cy, mut cw, mut ch) = (crop[0] as f32 * sw / 1000.0, crop[1] as f32 * sh / 1000.0, crop[2] as f32 * sw / 1000.0, crop[3] as f32 * sh / 1000.0);
    let want = w as f32 / h.max(1) as f32;
    if cw / ch > want {
        cx += (cw - ch * want) / 2.0;
        cw = ch * want;
    } else {
        cy += (ch - cw / want) / 2.0;
        ch = cw / want;
    }
    let mut o = Image::new(w, h);
    if src.px.is_empty() {
        return o;
    }
    let (kx, ky) = (cw / w as f32, ch / h as f32);
    let at = |x: i32, y: i32| src.px[(y.clamp(0, src.h as i32 - 1) as u32 * src.w + x.clamp(0, src.w as i32 - 1) as u32) as usize];
    for y in 0..h {
        let fy = cy + (y as f32 + 0.5) * ky - 0.5;
        let (y0, ty) = (prisma::audio::math::floor(fy), fy - prisma::audio::math::floor(fy));
        for x in 0..w {
            let fx = cx + (x as f32 + 0.5) * kx - 0.5;
            let (x0, tx) = (prisma::audio::math::floor(fx), fx - prisma::audio::math::floor(fx));
            let (xi, yi) = (x0 as i32, y0 as i32);
            let top = font::mix(at(xi, yi), at(xi + 1, yi), (tx * 255.0) as u32);
            let bot = font::mix(at(xi, yi + 1), at(xi + 1, yi + 1), (tx * 255.0) as u32);
            o.px[(y * w + x) as usize] = font::mix(top, bot, (ty * 255.0) as u32);
        }
    }
    o
}

/// Correzioni e filtro di una clip; `t` fa tremolare il film muto.
pub fn look(img: &mut Image, l: &Look, t: u32) {
    if l.auto {
        ops::auto_enhance(img);
    }
    if [l.exp, l.con, l.sat, l.temp, l.tint].iter().any(|&v| v != 0) {
        let f = |v: i16| v as f32 / 100.0;
        ops::adjust(img, &Adjust { exposure: f(l.exp) * 2.0, contrast: f(l.con), saturation: f(l.sat), temperature: f(l.temp), tint: f(l.tint), ..Adjust::default() });
    }
    const P: [Preset; 10] = [Preset::Mono, Preset::Noir, Preset::Sepia, Preset::Vintage, Preset::Fade, Preset::Chrome, Preset::Vivid, Preset::Portra, Preset::Warm, Preset::Cool];
    match l.filter {
        0 => {}
        f @ 1..=10 => ops::preset(img, P[f as usize - 1]),
        11 => {
            let mut b = img.clone();
            ops::box_blur(&mut b, (img.w / 90).max(1));
            for (p, q) in img.px.iter_mut().zip(&b.px) {
                // schermo: luce diffusa
                let sc = |s: u32| 255 - (255 - ((*p >> s) & 255)) * (255 - ((q >> s) & 255)) / 255;
                *p = font::mix(*p, sc(16) << 16 | sc(8) << 8 | sc(0), 150);
            }
        }
        12 => {
            ops::adjust(img, &Adjust { contrast: 0.2, saturation: -0.1, ..Adjust::default() });
            let r = ops::curve(&[(0, 0), (90, 80), (200, 225), (255, 255)]);
            let b = ops::curve(&[(0, 30), (90, 105), (200, 185), (255, 235)]);
            ops::apply_luts(img, &r, &ops::curve(&[(0, 8), (255, 250)]), &b);
            ops::vignette(img, -0.45, 0.5, 0.5);
        }
        _ => {
            ops::preset(img, Preset::Noir);
            let flick = (t / 83).wrapping_mul(2_654_435_761) >> 28;
            ops::adjust(img, &Adjust { exposure: flick as f32 / 60.0 - 0.1, ..Adjust::default() });
            ops::vignette(img, -0.6, 0.45, 0.6);
            let mut s = t.wrapping_mul(747_796_405) | 1;
            for p in img.px.iter_mut() {
                s ^= s << 13;
                s ^= s >> 17;
                s ^= s << 5;
                let g = (s >> 27) as i32 - 16;
                let v = (((*p >> 8) & 255) as i32 + g).clamp(0, 255) as u32;
                *p = 0xFF00_0000 | v * 0x01_0101;
            }
        }
    }
}

/// Immagine della clip `i` a `local` ms dal suo inizio: sorgente, inquadratura, colore.
pub fn clip(c: &Clip, local: u32, w: u32, h: u32, m: &mut dyn Media) -> Image {
    let crop = c.kb.map_or(FULL, |[a, b]| super::lerp4(a, b, local, c.dur()));
    let (sw, sh) = (w * 1000 / crop[2].max(1) as u32, h * 1000 / crop[3].max(1) as u32);
    let mut img = match source(m, &c.src, c.src_ms(local), sw.min(2400), sh.min(1600)) {
        Some(s) => fit(&s, crop, w, h),
        None => missing(w, h),
    };
    if !c.look.is_neutral() {
        look(&mut img, &c.look, local);
    }
    if !c.grade.is_empty() {
        grade::apply_all(&mut img, &c.grade, |n| m.lut(n));
    }
    if !c.keys.is_empty() {
        let k: [i32; 5] = core::array::from_fn(|p| value(&c.keys, p as u8, local));
        if k != [100, 0, 0, 100, 0] {
            let mut o = Image { w, h, px: vec![0xFF00_0000; (w * h) as usize] };
            place(&mut o, &img, k[1], k[2], k[3], k[4], k[0]);
            return o;
        }
    }
    img
}

/// Disegna `src` (grande quanto `dst`) su `dst`: spostata di `x`, `y` millesimi del quadro,
/// scalata (percento), ruotata (gradi, in senso orario) e con opacità (percento).
pub fn place(dst: &mut Image, src: &Image, x: i32, y: i32, scale: i32, rot: i32, opacity: i32) {
    let (w, h) = (dst.w as f32, dst.h as f32);
    let a = (opacity.clamp(0, 100) * 255 / 100) as u32;
    if a == 0 || src.px.is_empty() {
        return;
    }
    let s = (scale as f32 / 100.0).max(0.01);
    let (sn, cs) = prisma::audio::math::sincos(-(rot as f32) * core::f32::consts::PI / 180.0);
    let (cx, cy) = (w / 2.0 + x as f32 * w / 1000.0, h / 2.0 + y as f32 * h / 1000.0);
    // il riquadro che contiene l'immagine ruotata
    let r = (w * w + h * h) / 4.0;
    let ext = prisma::audio::math::sqrt(r) * s + 1.0;
    let (x0, x1) = ((cx - ext).max(0.0) as u32, ((cx + ext) as u32).min(dst.w));
    let (y0, y1) = ((cy - ext).max(0.0) as u32, ((cy + ext) as u32).min(dst.h));
    let (kx, ky) = (src.w as f32 / w, src.h as f32 / h);
    let at = |x: i32, y: i32| src.px[(y.clamp(0, src.h as i32 - 1) as u32 * src.w + x.clamp(0, src.w as i32 - 1) as u32) as usize];
    for py in y0..y1 {
        for px in x0..x1 {
            let (dx, dy) = (px as f32 + 0.5 - cx, py as f32 + 0.5 - cy);
            let (u, v) = ((dx * cs - dy * sn) / s + w / 2.0, (dx * sn + dy * cs) / s + h / 2.0);
            if u < 0.0 || v < 0.0 || u >= w || v >= h {
                continue;
            }
            let (fx, fy) = (u * kx - 0.5, v * ky - 0.5);
            let (xi, yi) = (prisma::audio::math::floor(fx), prisma::audio::math::floor(fy));
            let (tx, ty) = (((fx - xi) * 255.0) as u32, ((fy - yi) * 255.0) as u32);
            let (xi, yi) = (xi as i32, yi as i32);
            let top = font::mix(at(xi, yi), at(xi + 1, yi), tx);
            let bot = font::mix(at(xi, yi + 1), at(xi + 1, yi + 1), tx);
            let d = &mut dst.px[(py * dst.w + px) as usize];
            *d = font::mix(*d, font::mix(top, bot, ty), a);
        }
    }
}

/// Sorgente introvabile: grigio scuro a righe.
fn missing(w: u32, h: u32) -> Image {
    let mut i = Image::new(w, h);
    for (k, p) in i.px.iter_mut().enumerate() {
        let (x, y) = (k as u32 % w.max(1), k as u32 / w.max(1));
        *p = if (x + y) / 12 % 2 == 0 { 0xFF2A2A2E } else { 0xFF232327 };
    }
    i
}

fn ease(q: f32) -> f32 {
    let q = q.clamp(0.0, 1.0);
    q * q * (3.0 - 2.0 * q)
}

/// Transizione `kind` da `a` a `b` all'avanzamento `q` (0..1).
pub fn transition(kind: u8, a: &Image, b: &Image, q: f32) -> Image {
    let q = ease(q);
    let (w, h) = (a.w, a.h);
    let mut o = a.clone();
    let k = (q * 255.0) as u32;
    let wi = w as i32;
    match kind {
        2 | 3 => {
            let mid = if kind == 2 { 0xFF00_0000 } else { 0xFFFF_FFFF };
            for (i, p) in o.px.iter_mut().enumerate() {
                *p = if q < 0.5 { font::mix(a.px[i], mid, (q * 510.0) as u32) } else { font::mix(mid, b.px[i], ((q - 0.5) * 510.0) as u32) };
            }
        }
        4 | 5 | 6 => {
            let cut = (q * w as f32) as i32;
            for y in 0..h as usize {
                let row = y * w as usize;
                for x in 0..wi {
                    o.px[row + x as usize] = match kind {
                        // scorrimento: la nuova spinge via la vecchia verso sinistra
                        4 if x < wi - cut => a.px[row + (x + cut) as usize],
                        4 => b.px[row + (x - (wi - cut)) as usize],
                        // tendina con bordo morbido
                        5 => {
                            let soft = w as f32 * 0.03;
                            let e = ((q * (w as f32 + 2.0 * soft) - soft - x as f32) / soft).clamp(0.0, 1.0);
                            font::mix(a.px[row + x as usize], b.px[row + x as usize], (e * 255.0) as u32)
                        }
                        // cubo: le due facce si stringono e si allargano, quella di lato si scurisce
                        _ if x < wi - cut => {
                            let sx = (x as i64 * wi as i64 / (wi - cut).max(1) as i64) as usize;
                            font::mix(a.px[row + sx.min(w as usize - 1)], 0xFF00_0000, (q * 200.0) as u32)
                        }
                        _ => {
                            let sx = ((x - (wi - cut)) as i64 * wi as i64 / cut.max(1) as i64) as usize;
                            font::mix(b.px[row + sx.min(w as usize - 1)], 0xFF00_0000, ((1.0 - q) * 200.0) as u32)
                        }
                    };
                }
            }
        }
        7 => {
            let s = 1.0 + q * 0.6;
            let f = 1000.0 / s;
            let z = fit(a, [((1000.0 - f) / 2.0) as u16, ((1000.0 - f) / 2.0) as u16, f as u16, f as u16], w, h);
            for (i, p) in o.px.iter_mut().enumerate() {
                *p = font::mix(z.px[i], b.px[i], k);
            }
        }
        _ => {
            for (i, p) in o.px.iter_mut().enumerate() {
                *p = font::mix(a.px[i], b.px[i], k);
            }
        }
    }
    o
}

/// Chiave cromatica: copre `dst` con `src` dove `src` non è del colore di fondo.
fn key(dst: &mut Image, src: &Image, blue: bool) {
    for (d, &s) in dst.px.iter_mut().zip(&src.px) {
        let (r, g, b) = (((s >> 16) & 255) as i32, ((s >> 8) & 255) as i32, (s & 255) as i32);
        let (k, o1, o2) = if blue { (b, r, g) } else { (g, r, b) };
        let spill = k - o1.max(o2);
        let a = (255 - (spill - 20) * 255 / 60).clamp(0, 255) as u32;
        if a == 0 {
            continue;
        }
        // il bordo perde la tinta del fondo
        let lim = o1.max(o2).max(k - spill.max(0) / 2);
        let s2 = if blue { (r as u32) << 16 | (g as u32) << 8 | lim.min(b) as u32 } else { (r as u32) << 16 | (lim.min(g) as u32) << 8 | b as u32 };
        *d = font::mix(*d, s2, a);
    }
}

/// Copia `src` in `dst` a (x, y) con opacità `a`.
fn paste(dst: &mut Image, src: &Image, x: i32, y: i32, a: u32) {
    for sy in 0..src.h as i32 {
        let dy = y + sy;
        if dy < 0 || dy >= dst.h as i32 {
            continue;
        }
        for sx in 0..src.w as i32 {
            let dx = x + sx;
            if dx >= 0 && dx < dst.w as i32 {
                let d = &mut dst.px[(dy as u32 * dst.w + dx as u32) as usize];
                *d = font::mix(*d, src.px[(sy as u32 * src.w + sx as u32) as usize], a);
            }
        }
    }
}

/// Il fotogramma del progetto all'istante `t` (ms), grande `w`×`h`.
pub fn frame(p: &Project, t: u32, w: u32, h: u32, m: &mut dyn Media) -> Image {
    if p.seqs.is_empty() {
        frame_in(p, t, w, h, m)
    } else {
        frame_in(p, t, w, h, &mut Nest { p, m })
    }
}

fn frame_in(p: &Project, t: u32, w: u32, h: u32, m: &mut dyn Media) -> Image {
    let (w, h) = (w.max(2), h.max(2));
    if !p.audible("V1") {
        return overlays(p, t, Image { w, h, px: vec![0xFF00_0000; (w * h) as usize] }, m);
    }
    let s = p.starts();
    let mut img = None;
    // transizione a cavallo del taglio: metà prima, metà dopo
    for j in 1..p.clips.len() {
        let (a, b) = (&p.clips[j - 1], &p.clips[j]);
        if b.tr == 0 {
            continue;
        }
        let d = (b.trms as u32).min(a.dur()).min(b.dur()).max(2);
        if t + d / 2 >= s[j] && t < s[j] + d / 2 {
            let q = (t + d / 2 - s[j]) as f32 / d as f32;
            let ia = clip(a, (t.min(s[j] - 1)) - s[j - 1], w, h, m);
            let ib = clip(b, t.saturating_sub(s[j]), w, h, m);
            img = Some(transition(b.tr, &ia, &ib, q));
            break;
        }
    }
    let img = img.unwrap_or_else(|| match p.at(t) {
        Some((i, l)) => clip(&p.clips[i], l, w, h, m),
        None => Image { w, h, px: vec![0xFF00_0000; (w * h) as usize] },
    });
    overlays(p, t, img, m)
}

/// Video collegati (per corsia, la più alta sopra) e titoli.
fn overlays(p: &Project, t: u32, mut img: Image, m: &mut dyn Media) -> Image {
    let (w, h) = (img.w, img.h);
    let mut order: Vec<usize> = (0..p.overs.len()).filter(|&i| p.audible(&pro::vtrack(p.overs[i].lane))).collect();
    order.sort_by_key(|&i| p.overs[i].lane);
    for o in order.into_iter().map(|i| &p.overs[i]) {
        let at = p.abs(o.anchor, o.off);
        if t < at || t >= at + o.dur() {
            continue;
        }
        let (l, src_t) = (t - at, o.from + (t - at));
        let edge = (l.min(at + o.dur() - t) as f32 / 300.0).min(1.0);
        let pic = |m: &mut dyn Media, w: u32, h: u32| source(m, &o.src, src_t, w, h).map_or_else(|| missing(w, h), |s| fit(&s, FULL, w, h));
        match o.mode {
            1 => {
                let pw = (w * o.pip[2] as u32 / 1000).max(8);
                let ph = pw * h / w;
                let x = ((w - pw) * o.pip[0] as u32 / 1000) as i32;
                let y = ((h - ph) * o.pip[1] as u32 / 1000) as i32;
                let b = (w / 240).max(1) as i32;
                gen::fill_rect(&mut img, (x + b) as f32, (y + b * 2) as f32, pw as f32 + 2.0 * b as f32, ph as f32 + 2.0 * b as f32, ((edge * 90.0) as u32) << 24);
                gen::fill_rect(&mut img, (x - b) as f32, (y - b) as f32, (pw as i32 + 2 * b) as f32, (ph as i32 + 2 * b) as f32, ((edge * 255.0) as u32) << 24 | 0xFFFFFF);
                let s = pic(m, pw, ph);
                paste(&mut img, &s, x, y, (edge * 255.0) as u32);
            }
            2 => {
                // metà destra, entra scorrendo
                let half = w / 2;
                let s = pic(m, half, h);
                let x = w as i32 - (half as f32 * ease(edge)) as i32;
                paste(&mut img, &s, x, 0, 255);
                gen::fill_rect(&mut img, x as f32 - 1.0, 0.0, 2.0, h as f32, 0xFFFFFFFF);
            }
            3 => {
                let gap = (w / 60).max(2);
                let tw = (w - 3 * gap) / 2;
                let th = tw * 9 / 16;
                let y = ((h - th) / 2) as i32;
                let left = fit(&img, FULL, tw, th);
                let mut bg = Image { w, h, px: vec![0xFF111114; (w * h) as usize] };
                paste(&mut bg, &left, gap as i32, y, 255);
                let s = pic(m, tw, th);
                paste(&mut bg, &s, (2 * gap + tw) as i32, y, 255);
                let a = (edge * 255.0) as u32;
                for (d, s) in img.px.iter_mut().zip(&bg.px) {
                    *d = font::mix(*d, *s, a);
                }
            }
            4 | 5 => {
                let s = pic(m, w, h);
                key(&mut img, &s, o.mode == 5);
            }
            _ if !o.keys.is_empty() => {
                let s = pic(m, w, h);
                let k: [i32; 5] = core::array::from_fn(|q| value(&o.keys, q as u8, l));
                place(&mut img, &s, k[1], k[2], k[3], k[4], (k[0] as f32 * edge) as i32);
            }
            _ => {
                let s = pic(m, w, h);
                paste(&mut img, &s, 0, 0, (edge * 255.0) as u32);
            }
        }
    }
    if !p.audible("T") {
        return img;
    }
    for ti in &p.titles {
        let at = p.abs(ti.anchor, ti.off);
        if t >= at && t < at + ti.len {
            title(&mut img, ti, &p.fill(&ti.text), &p.fill(&ti.sub), t - at);
        }
    }
    img
}

/// Titolo animato: `l` ms dal suo inizio.
pub fn title(img: &mut Image, ti: &Title, text: &str, sub: &str, l: u32) {
    let (w, h) = (img.w as f32, img.h as f32);
    let len = ti.len.max(1);
    let fade = (l.min(len - l) as f32 / 400.0).min(1.0);
    let q = l as f32 / len as f32;
    let alpha = |f: f32| ((f.clamp(0.0, 1.0) * 255.0) as u32) << 24;
    let big = Ink { size: h * 0.085, weight: 0.1, track: 0.06 };
    let small = Ink { size: h * 0.038, weight: 0.11, track: 0.12 };
    let center = |img: &mut Image, s: &str, y: f32, ink: Ink, c: u32| font::draw(img, s, (w - font::width(s, ink)) / 2.0, y, ink, c, true);
    match ti.style {
        1 => {
            // terzo inferiore: barra che entra da sinistra
            let k = ease(l as f32 / 450.0) * fade.max(if l < 450 { 1.0 } else { 0.0 });
            let ink = Ink { size: h * 0.05, ..big };
            let bw = font::width(text, ink).max(font::width(sub, small)) + h * 0.1;
            let x = -bw + (bw + w * 0.06) * k;
            gen::fill_rect(img, x, h * 0.7, bw, h * 0.15, alpha(fade * 0.62));
            gen::fill_rect(img, x + bw - h * 0.012, h * 0.7, h * 0.012, h * 0.15, alpha(fade) | 0xFFC23A);
            font::draw(img, text, x + h * 0.04, h * 0.725, ink, alpha(fade) | 0xFFFFFF, false);
            font::draw(img, sub, x + h * 0.04, h * 0.8, small, alpha(fade) | 0xD8D8D8, false);
        }
        2 => {
            let ink = Ink { size: h * 0.12, weight: 0.08, track: 0.04 + 0.18 * q };
            center(img, text, h * 0.42, ink, alpha(fade) | 0xFFFFFF);
            center(img, sub, h * 0.6, small, alpha(fade) | 0xE0E0E0);
        }
        3 => {
            // rivelazione: il testo appare da sinistra dietro una linea
            let mut tmp = img.clone();
            let ink = big;
            let tw = font::width(text, ink);
            let x0 = (w - tw) / 2.0;
            font::draw(&mut tmp, text, x0, h * 0.44, ink, alpha(fade) | 0xFFFFFF, true);
            let cut = x0 - h * 0.05 + (tw + h * 0.1) * ease(l as f32 / 900.0);
            for y in 0..img.h {
                for x in 0..(cut.max(0.0) as u32).min(img.w) {
                    let i = (y * img.w + x) as usize;
                    img.px[i] = tmp.px[i];
                }
            }
            gen::fill_rect(img, x0 - h * 0.05, h * 0.565, (tw + h * 0.1) * ease(l as f32 / 700.0), (h * 0.006).max(1.0), alpha(fade) | 0xFFFFFF);
            center(img, sub, h * 0.6, small, alpha(fade * ease((l as f32 - 600.0) / 500.0)) | 0xE6E6E6);
        }
        4 => {
            let n = (l / 70) as usize;
            let shown: String = text.chars().take(n).collect();
            let ink = Ink { size: h * 0.065, weight: 0.12, track: 0.1 };
            let x = (w - font::width(text, ink)) / 2.0;
            font::draw(img, &shown, x, h * 0.45, ink, alpha(fade) | 0xFFFFFF, true);
            if (l / 400) % 2 == 0 || n < text.chars().count() {
                let cx = x + font::width(&shown, ink) + h * 0.015;
                gen::fill_rect(img, cx, h * 0.45, h * 0.03, ink.size, alpha(fade) | 0xFFFFFF);
            }
            center(img, sub, h * 0.58, small, alpha(fade * if n >= text.chars().count() { 1.0 } else { 0.0 }) | 0xDDDDDD);
        }
        5 => {
            let bar = h * 0.13 * ease(l as f32 / 600.0).min(ease((len - l) as f32 / 600.0));
            gen::fill_rect(img, 0.0, 0.0, w, bar, 0xFF000000);
            gen::fill_rect(img, 0.0, h - bar, w, bar + 1.0, 0xFF000000);
            center(img, text, h * 0.45, Ink { track: 0.3, ..big }, alpha(fade) | 0xFFFFFF);
            center(img, sub, h * 0.6, small, alpha(fade) | 0xDDDDDD);
        }
        6 => {
            let y = h * (0.5 - 0.08 * q);
            center(img, text, y, Ink { weight: 0.07, ..big }, alpha(fade) | 0xFFFFFF);
            center(img, sub, y + h * 0.13, small, alpha(fade) | 0xEEEEEE);
        }
        7 => {
            let s = 0.6 + 0.55 * ease(q * 1.4);
            let ink = Ink { size: h * 0.1 * s, weight: 0.1, track: 0.05 };
            center(img, text, h * 0.46 - ink.size / 2.0, ink, alpha(fade) | 0xFFFFFF);
            center(img, sub, h * 0.62, small, alpha(fade) | 0xEEEEEE);
        }
        8 => {
            let ink = Ink { size: h * 0.06, weight: 0.11, track: 0.08 };
            let bw = font::width(text, ink).max(font::width(sub, small)) + h * 0.16;
            let bh = if sub.is_empty() { h * 0.16 } else { h * 0.22 };
            let (bx, by) = ((w - bw) / 2.0, (h - bh) / 2.0);
            gen::fill_rect(img, bx, by, bw, bh, alpha(fade * 0.88) | 0xF7F4EE);
            center(img, text, by + h * 0.05, ink, alpha(fade) | 0x1C1C1E);
            center(img, sub, by + h * 0.14, small, alpha(fade) | 0x5A5A60);
        }
        9 => {
            // titoli di coda: salgono dal basso
            let lines: Vec<&str> = core::iter::once(text).chain(sub.split('|')).filter(|s| !s.trim().is_empty()).collect();
            let step = h * 0.09;
            let total = h + step * lines.len() as f32;
            let y0 = h - total * q;
            for (i, s) in lines.iter().enumerate() {
                let ink = if i == 0 { Ink { size: h * 0.06, ..big } } else { small };
                center(img, s.trim(), y0 + i as f32 * step, ink, alpha(fade) | 0xFFFFFF);
            }
        }
        _ => {
            center(img, text, h * 0.42, big, alpha(fade) | 0xFFFFFF);
            center(img, sub, h * 0.42 + big.size * 1.5, small, alpha(fade) | 0xEEEEEE);
        }
    }
}

// ---------------------------------------------------------------- audio

/// Mescola tutto il suono del progetto: stereo a `gen::RATE`, lungo quanto il filmato
/// (il mixer è in `mixer`: bus, effetti, loudness).
pub fn audio(p: &Project, m: &mut dyn Media) -> Pcm {
    mix(p, m).pcm
}

/// Il mix con i livelli e la loudness, per la pagina Audio.
pub fn mix(p: &Project, m: &mut dyn Media) -> super::mixer::Mix {
    if p.seqs.is_empty() {
        super::mixer::mixdown(p, m)
    } else {
        super::mixer::mixdown(p, &mut Nest { p, m })
    }
}

// ---------------------------------------------------------------- sorgenti da file

/// Sorgenti da file letti con `load` (server MCP, test): filmati con `prisma::video::Movie`,
/// foto con `prisma::image`, suoni con `prisma::audio` o dalla traccia audio del contenitore,
/// brani di Diapason sintetizzati.
pub struct Library {
    pub load: fn(&str) -> Option<Vec<u8>>,
    files: BTreeMap<String, Option<Vec<u8>>>,
    movies: BTreeMap<String, Option<prisma::video::Movie>>,
    stills: BTreeMap<String, Option<Image>>,
    luts: BTreeMap<String, Option<Rc<Lut>>>,
}

impl Library {
    pub fn new(load: fn(&str) -> Option<Vec<u8>>) -> Library {
        Library { load, files: BTreeMap::new(), movies: BTreeMap::new(), stills: BTreeMap::new(), luts: BTreeMap::new() }
    }
    fn bytes(&mut self, src: &str) -> Option<&Vec<u8>> {
        let load = self.load;
        self.files.entry(src.into()).or_insert_with(|| load(src)).as_ref()
    }
    fn still(&mut self, src: &str) -> Option<&Image> {
        if !self.stills.contains_key(src) {
            let i = self.bytes(src).and_then(|b| prisma::image::decode(b).ok());
            self.stills.insert(src.into(), i);
        }
        self.stills[src].as_ref()
    }
    fn movie(&mut self, src: &str) -> Option<&mut prisma::video::Movie> {
        if !self.movies.contains_key(src) {
            let mv = self.bytes(src).and_then(|b| prisma::video::Movie::open(b).ok());
            self.movies.insert(src.into(), mv);
        }
        self.movies.get_mut(src)?.as_mut()
    }
}

impl Media for Library {
    fn frame(&mut self, src: &str, ms: u32, _w: u32, _h: u32) -> Option<Image> {
        if let Some(i) = self.still(src) {
            return Some(i.clone());
        }
        self.movie(src)?.frame(ms as u64).cloned()
    }
    fn audio(&mut self, src: &str) -> Option<Pcm> {
        let b = self.bytes(src)?;
        if src.ends_with(".diapason") {
            return super::super::diapason::Song::from_text(core::str::from_utf8(b).ok()?).ok().map(|s| super::super::diapason::render_at(&s, gen::RATE));
        }
        prisma::audio::decode(b).ok().or_else(|| track_audio(b))
    }
    fn info(&mut self, src: &str) -> Option<u32> {
        if self.still(src).is_some() {
            return Some(0);
        }
        if let Some(mv) = self.movie(src) {
            return Some(mv.ms.min(u32::MAX as u64) as u32);
        }
        let b = self.bytes(src)?;
        prisma::probe::probe(b).map(|i| i.ms.min(u32::MAX as u64) as u32)
    }
    fn lut(&mut self, name: &str) -> Option<Rc<Lut>> {
        if !self.luts.contains_key(name) {
            let l = self.bytes(name).and_then(|b| core::str::from_utf8(b).ok()).and_then(|s| Lut::parse(s).ok()).map(Rc::new);
            self.luts.insert(name.into(), l);
        }
        self.luts[name].clone()
    }
}

/// Audio della prima traccia PCM o FLAC di un contenitore.
pub fn track_audio(b: &[u8]) -> Option<Pcm> {
    use prisma::container::Codec;
    let d = prisma::container::demux(b).ok()?;
    let t = d.tracks.iter().find(|t| !t.video && matches!(t.codec, Codec::Pcm | Codec::Flac))?;
    let body = d.packets.iter().filter(|p| p.track == t.id);
    if t.codec == Codec::Flac {
        let mut f = t.codec_private.clone();
        body.for_each(|p| f.extend_from_slice(&p.data));
        return prisma::audio::flac::decode(&f).ok();
    }
    if t.bits != 16 {
        return None;
    }
    let data = body.flat_map(|p| p.data.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]))).collect();
    Some(Pcm { rate: t.rate, channels: t.channels, data })
}

#[cfg(test)]
mod tests {
    use super::super::{Clip, Project};
    use super::*;

    pub struct Nothing;
    impl Media for Nothing {
        fn frame(&mut self, _: &str, _: u32, _: u32, _: u32) -> Option<Image> {
            None
        }
        fn audio(&mut self, _: &str) -> Option<Pcm> {
            None
        }
        fn info(&mut self, _: &str) -> Option<u32> {
            None
        }
    }

    fn avg(i: &Image) -> [u32; 3] {
        let n = i.px.len().max(1) as u32;
        [16, 8, 0].map(|s| i.px.iter().map(|p| (p >> s) & 255).sum::<u32>() / n)
    }

    #[test]
    fn frames_follow_the_timeline() {
        let mut p = Project::new("t");
        p.push(Clip::new("gen:bg-ink", 0, 2000));
        p.push(Clip::new("gen:bg-mist", 0, 2000));
        p.clips[1].set("tr", "black").unwrap();
        let m = &mut Nothing;
        let dark = avg(&frame(&p, 100, 64, 36, m));
        let light = avg(&frame(&p, 3500, 64, 36, m));
        assert!(dark[0] < 60 && light[0] > 150, "{dark:?} {light:?}");
        // a metà della dissolvenza al nero: nero
        assert!(avg(&frame(&p, 2000, 64, 36, m))[0] < 12);
        // titoli: il quadro cambia
        let before = frame(&p, 500, 96, 54, m);
        p.title(0, 2000, 0, "Ciao", "");
        assert_ne!(frame(&p, 500, 96, 54, m).px, before.px);
        // dopo la fine: nero
        assert_eq!(avg(&frame(&p, 9000, 8, 8, m)), [0, 0, 0]);
    }

    #[test]
    fn every_transition_style_and_overlay() {
        let m = &mut Nothing;
        let a = gen::frame("bg-ink", 0, 80, 45).unwrap();
        let b = gen::frame("bg-mist", 0, 80, 45).unwrap();
        for k in 1..8 {
            assert_eq!(transition(k, &a, &b, 0.0).px, a.px, "{k}");
            let end = transition(k, &a, &b, 1.0);
            assert!(avg(&end)[0] > 140, "{k}");
        }
        for style in 0..10 {
            let mut p = Project::new("t");
            p.push(Clip::new("gen:bg-ink", 0, 3000));
            p.title(0, 3000, style, "Titolo è qui", "sotto|riga");
            let f = frame(&p, 1500, 160, 90, m);
            assert!(f.px.iter().any(|&q| q & 255 > 180), "stile {style}");
        }
        for mode in 0..6u8 {
            let mut p = Project::new("t");
            p.push(Clip::new("gen:bg-ink", 0, 3000));
            p.connect(
                0,
                if mode >= 4 {
                    if mode == 4 {
                        "gen:green"
                    } else {
                        "gen:blue"
                    }
                } else {
                    "gen:bg-mist"
                },
                0,
                3000,
                mode,
            );
            let f = frame(&p, 1500, 160, 90, m);
            assert!(f.px.iter().any(|&q| (q >> 16) & 255 > 140), "modo {mode}");
            if mode >= 4 {
                // il fondo verde/blu sparisce: resta il nero del fondo
                assert!(f.px.iter().filter(|&&q| (q >> 8) & 255 > 150 && (q >> 16) & 255 < 60).count() < 30, "chiave {mode}");
            }
        }
    }

    #[test]
    fn looks_and_ken_burns() {
        let m = &mut Nothing;
        let mut c = Clip::new("gen:bars", 0, 4000);
        let plain = clip(&c, 0, 70, 40, m);
        for f in 1..super::super::FILTERS.len() {
            c.look.filter = f as u8;
            assert_ne!(clip(&c, 0, 70, 40, m).px, plain.px, "filtro {f}");
        }
        c.look = Look { exp: 50, ..Look::default() };
        assert!(avg(&clip(&c, 0, 70, 40, m))[0] > avg(&plain)[0]);
        c.look = Look::default();
        c.kb = Some([FULL, [0, 0, 140, 1000]]);
        // alla fine si vede solo la prima barra (grigia)
        let end = clip(&c, 3999, 70, 40, m);
        let px = end.px[20 * 70 + 35];
        assert!(((px >> 16) & 255).abs_diff(px & 255) < 20, "{px:x}");
    }

    #[test]
    fn keyframes_grade_nesting_and_tracks() {
        let m = &mut Nothing;
        let mut p = Project::new("t");
        p.push(Clip::new("gen:bg-mist", 0, 2000));
        let plain = frame(&p, 1000, 64, 36, m);
        // opacità a zero: nero; scala a metà: gli angoli neri, il centro no
        p.clips[0].keys = super::super::pro::parse_keys("opacity:0:0").unwrap();
        assert_eq!(avg(&frame(&p, 1000, 64, 36, m)), [0, 0, 0]);
        p.clips[0].keys = super::super::pro::parse_keys("scale:0:50,rot:0:0,x:0:0").unwrap();
        let near = |a: u32, b: u32| [16, 8, 0].iter().all(|s| ((a >> s) & 255).abs_diff((b >> s) & 255) < 12);
        let f = frame(&p, 1000, 64, 36, m);
        assert_eq!(f.px[0] & 0xFFFFFF, 0);
        assert!(near(f.px[18 * 64 + 32], plain.px[18 * 64 + 32]));
        // spostata tutta a destra: la metà sinistra è nera
        p.clips[0].keys = super::super::pro::parse_keys("x:0:500").unwrap();
        let f = frame(&p, 1000, 64, 36, m);
        assert_eq!((f.px[18 * 64 + 10] & 0xFFFFFF, near(f.px[18 * 64 + 50], plain.px[18 * 64 + 18])), (0, true));
        place(&mut Image::new(8, 8), &plain, 0, 0, 100, 45, 100);
        // un nodo colore cambia il fotogramma; spento no
        p.clips[0].keys.clear();
        p.clips[0].set("node", "gain:-60,-60,-60,0").unwrap();
        assert!(avg(&frame(&p, 1000, 64, 36, m))[1] < avg(&plain)[1]);
        p.clips[0].grade[0].off = true;
        assert_eq!(frame(&p, 1000, 64, 36, m).px, plain.px);
        // sequenza annidata: stesso fotogramma di prima
        let mut q = Project::new("q");
        q.push(Clip::new("gen:bg-ink", 0, 1000));
        q.push(Clip::new("gen:bg-mist", 0, 2000));
        let want = frame(&q, 1500, 64, 36, m);
        q.compound(0, 1, "Dentro").unwrap();
        assert_eq!(frame(&q, 1500, 64, 36, m).px, want.px);
        assert_eq!(audio(&q, m).frames(), 3000 * 48);
        // V1 muta: nero
        q.set_flag("V1", super::super::pro::MUTE, true);
        assert_eq!(avg(&frame(&q, 1500, 32, 18, m)), [0, 0, 0]);
        // lo spazio vuoto è nero
        q.tracks.clear();
        q.remove_range(0, 500, false);
        assert_eq!(avg(&frame(&q, 200, 16, 9, m)), [0, 0, 0]);
    }

    #[test]
    fn audio_mix_and_ducking() {
        let m = &mut Nothing;
        let mut p = Project::new("t");
        p.push(Clip::new("gen:bg-ink", 0, 4000));
        p.music = "music:sereno".into();
        p.sound(2000, "sfx:ding", 0, 1500, 2);
        let a = audio(&p, m);
        assert_eq!(a.frames(), 4000 * 48);
        let rms = |x: &[i16]| (x.iter().map(|&v| v as f64 * v as f64).sum::<f64>() / x.len() as f64) as i64;
        let before = rms(&a.data[2 * 48_000 * 1..2 * 48_000 * 2 - 9600]);
        assert!(before > 1000);
        // con l'abbassamento la musica sotto il campanello scende
        p.sounds[0].duck = true;
        p.sounds[0].vol = 0;
        let b = audio(&p, m);
        let under = rms(&b.data[2 * 48_000 * 2 + 20_000..2 * 48_000 * 3]);
        let free = rms(&a.data[2 * 48_000 * 2 + 20_000..2 * 48_000 * 3]);
        assert!(under * 4 < free, "{under} {free}");
    }
}
