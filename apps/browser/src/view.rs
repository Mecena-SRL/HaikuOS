//! Disegno della display list di una pagina nell'area del contenuto, con scorrimento.
//! Le coordinate della pagina sono px CSS; `zoom` converte in px dello schermo.

use crate::surface::RgbSurface;
use haiku_gui::layout::Rect as GRect;
use haiku_gui::render::Canvas;
use haiku_gui::Tok;
use web::css::values::Color;
use web::image::ImageCache;
use web::image::svg::{cos, sin, sqrt};
use web::layout::{BulletKind, Item, Page, Paint};

fn rgb(c: Color) -> u32 {
    (c.r as u32) << 16 | (c.g as u32) << 8 | c.b as u32
}

fn set_ink(s: &mut RgbSurface, c: Color) {
    s.ink = Some(rgb(c));
    s.alpha = c.a;
}

/// Disegna `page` in `area` (px dello schermo) a partire da `scroll` (px CSS) con fattore `zoom`,
/// con le animazioni CSS al tempo `t` (ms dal caricamento).
pub fn paint_page(s: &mut RgbSurface, page: &Page, images: Option<&ImageCache>, area: GRect, scroll: f32, zoom: f32, t: f32) {
    let saved_clip = s.clip;
    s.clip = area;
    let tx = |x: f32| area.x + crate::rnd(x * zoom);
    let tl = |v: f32| (crate::rnd(v * zoom)).max(1);
    set_ink(s, page.background);
    s.fill(area, Tok::T1);
    // Prima il flusso, poi i box fissi e appiccicosi spostati per lo scorrimento.
    let pinned = page.pins.iter().flat_map(|p| {
        let d = p.dy(scroll);
        p.items.iter().map(move |i| (i, d))
    });
    let all: alloc::vec::Vec<(&Item, f32)> = page.items.iter().map(|i| (i, 0.0)).chain(pinned).collect();
    let mut clips: alloc::vec::Vec<GRect> = alloc::vec::Vec::new();
    // Animazioni aperte: opacità, spostamento, rotazione e scala cumulati.
    let mut anims: alloc::vec::Vec<(f32, f32, f32, Option<(f32, f32)>)> = alloc::vec::Vec::new();
    let mut layers: alloc::vec::Vec<Layer> = alloc::vec::Vec::new();
    let mut k = 0;
    while k < all.len() {
        let (it, d) = all[k];
        k += 1;
        let owned;
        let it = match (it, anims.last()) {
            (Item::Anim { spec: Some(a) }, top) => {
                let (o0, x0, y0, _) = top.copied().unwrap_or((1.0, 0.0, 0.0, None));
                let (o, x, y) = a.at(t).unwrap_or(a.base);
                anims.push((o0 * o, x0 + x, y0 + y, a.spin_at(t)));
                continue;
            }
            (Item::Anim { spec: None }, _) => {
                anims.pop();
                continue;
            }
            (_, Some(&(o, x, y, _))) if o != 1.0 || x != 0.0 || y != 0.0 => {
                let mut c = it.clone();
                c.translate(x, y);
                c.fade(o);
                owned = c;
                &owned
            }
            _ => it,
        };
        let ty = |y: f32| area.y + crate::rnd((y + d - scroll) * zoom);
        match it {
            Item::Layer { spec: Some(l) } => {
                let mut m = l.m;
                if l.anim {
                    if let Some((r, sc)) = anims.last().and_then(|a| a.3) {
                        m = web::css::cascade::mul(m, web::css::cascade::mul(web::css::cascade::rotation(r), [sc, 0.0, 0.0, sc]));
                    }
                }
                let b = GRect::new(tx(l.bounds.x), ty(l.bounds.y), crate::rnd(l.bounds.w * zoom) + 1, crate::rnd(l.bounds.h * zoom) + 1);
                let src = clip_inter(b, GRect::new(0, 0, s.w, s.h));
                let o = (area.x as f32 + l.origin.0 * zoom, area.y as f32 + (l.origin.1 + d - scroll) * zoom);
                let det = m[0] * m[3] - m[1] * m[2];
                // Troppi livelli annidati (costo 2^n), matrice degenere o identità senza filtri: disegno diretto.
                let plain = layers.len() >= 3 || det.abs() < 1e-4 || src.w <= 0 || src.h <= 0 || (l.filter.is_none() && m.iter().zip([1.0, 0.0, 0.0, 1.0]).all(|(a, b)| (a - b).abs() < 1e-4));
                let dst = clip_inter(s.clip, bbox(b, m, o));
                let end = close_of(&all, k);
                if !plain && (dst.w <= 0 || dst.h <= 0) {
                    k = end + 1;
                    continue;
                }
                let bg = if plain { alloc::vec::Vec::new() } else { grab(s, src) };
                if !plain {
                    paint_rect(s, src, 0);
                }
                layers.push(Layer { open: k, plain, src, dst, m, o, filter: l.filter, bg, black: alloc::vec::Vec::new(), clip: s.clip });
                if !plain {
                    s.clip = src;
                }
            }
            Item::Layer { spec: None } => {
                let Some(l) = layers.last_mut() else { continue };
                if l.plain {
                    layers.pop();
                } else if l.black.is_empty() {
                    // Seconda passata su bianco: dalle due si ricavano colore e alfa.
                    l.black = grab(s, l.src);
                    paint_rect(s, l.src, 0xff_ffff);
                    k = l.open;
                } else {
                    let l = layers.pop().unwrap();
                    composite(s, &l, zoom);
                    s.clip = l.clip;
                }
            }
            _ => draw(s, page, images, it, tx, ty, tl, zoom, scroll - d, scroll - d + area.h as f32 / zoom, &mut clips),
        }
    }
    s.ink = None;
    s.alpha = 255;
    s.clip = saved_clip;
}

#[allow(clippy::too_many_arguments)]
fn draw(s: &mut RgbSurface, page: &Page, images: Option<&ImageCache>, it: &Item, tx: impl Fn(f32) -> i32, ty: impl Fn(f32) -> i32, tl: impl Fn(f32) -> i32, zoom: f32, top: f32, bottom: f32, clips: &mut alloc::vec::Vec<GRect>) {
    {
        match it {
            Item::Clip { rect: Some(r) } => {
                clips.push(s.clip);
                let g = GRect::new(tx(r.x), ty(r.y), crate::rnd(r.w * zoom), crate::rnd(r.h * zoom));
                s.clip = clip_inter(s.clip, g);
            }
            Item::Clip { rect: None } => {
                if let Some(c) = clips.pop() {
                    s.clip = c;
                }
            }
            Item::Rect { rect, color } => {
                if rect.y > bottom || rect.y + rect.h < top || color.a == 0 {
                    return;
                }
                set_ink(s, *color);
                // Bordi sottili: almeno un pixel, mai spariti per arrotondamento.
                let (x0, y0) = (tx(rect.x), ty(rect.y));
                let x1 = tx(rect.x + rect.w).max(x0 + 1);
                let y1 = ty(rect.y + rect.h).max(y0 + 1);
                s.fill(GRect::new(x0, y0, x1 - x0, y1 - y0), Tok::T0);
            }
            Item::Text { x, y, w, text, color, size, bold, underline, strike, mono, font, .. } => {
                if *y > bottom || *y + size * 1.3 < top {
                    return;
                }
                set_ink(s, *color);
                let px = crate::rnd(size * zoom);
                let (sx, sy) = (tx(*x), ty(*y));
                if *mono {
                    // Griglia a 0,6 em: un carattere alla volta, come misurato dal layout.
                    let step = size * 0.6 * zoom;
                    let mut buf = [0u8; 4];
                    for (i, ch) in text.chars().enumerate() {
                        let cx = sx + crate::rnd(i as f32 * step);
                        s.vtext(cx, sy, px, ch.encode_utf8(&mut buf), Tok::T0);
                    }
                } else {
                    let web = images.and_then(|c| c.fonts.get((*font as usize).wrapping_sub(1))).and_then(|f| haiku_gui::ttf::Font::parse(&f.data));
                    // Grassetto sintetico: seconda passata spostata di un pixel.
                    for dx in [0, 1].into_iter().take(1 + *bold as usize) {
                        match &web {
                            Some(f) => {
                                haiku_gui::vfont::draw_text_with(s, f, sx + dx, sy, px, text, Tok::T0);
                            }
                            None => {
                                s.vtext(sx + dx, sy, px, text, Tok::T0);
                            }
                        }
                    }
                }
                let line = crate::rnd((size / 14.0) * zoom).max(1);
                let ww = tl(*w);
                if *underline {
                    s.fill(GRect::new(sx, sy + (size * 0.95 * zoom) as i32, ww, line), Tok::T0);
                }
                if *strike {
                    s.fill(GRect::new(sx, sy + (size * 0.55 * zoom) as i32, ww, line), Tok::T0);
                }
            }
            Item::Bullet { x, y, size, kind, color } => {
                set_ink(s, *color);
                let (bx, by, d) = (tx(*x), ty(*y), tl(*size));
                match kind {
                    BulletKind::Square => s.fill(GRect::new(bx, by, d, d), Tok::T0),
                    BulletKind::Disc | BulletKind::Circle => {
                        // Cerchio pieno riga per riga (il poligono lasciava un alone doppio).
                        let r2 = (d * d) as f32 / 4.0;
                        for j in 0..d {
                            let dy = j as f32 + 0.5 - d as f32 / 2.0;
                            let (q, mut hw) = (r2 - dy * dy, 0);
                            while ((hw + 1) * (hw + 1)) as f32 <= q { hw += 1; }
                            s.fill(GRect::new(bx + d / 2 - hw, by + j, (hw * 2 + (d & 1)).max(1), 1), Tok::T0);
                        }
                        if *kind == BulletKind::Circle && d >= 4 {
                            set_ink(s, page.background);
                            s.fill(GRect::new(bx + d / 4 + 1, by + d / 4 + 1, d - d / 2 - 2, d - d / 2 - 2), Tok::T0);
                        }
                    }
                }
            }
            Item::Anim { .. } | Item::Layer { .. } => {}
            Item::Fill { rect, .. } | Item::Ring { rect, .. } | Item::Shadow { rect, .. } if rect.y > bottom + 64.0 || rect.y + rect.h < top - 64.0 => {}
            Item::Fill { rect, radius, paint } => {
                let b = (tx(rect.x) as f32, ty(rect.y) as f32, rect.w * zoom, rect.h * zoom);
                let r = radius * zoom;
                let cov = |x: f32, y: f32| cover(x, y, b, r, 1.0);
                match paint {
                    Paint::Color(c) => shade(s, b, 0.0, cov, |_, _| (rgb(*c), c.a as u32)),
                    Paint::Gradient(g) => {
                        let (dx, dy) = (sin(g.angle.to_radians()), -cos(g.angle.to_radians()));
                        let (cx, cy) = (b.0 + b.2 / 2.0, b.1 + b.3 / 2.0);
                        let len = if g.radial { sqrt(b.2 * b.2 + b.3 * b.3) / 2.0 } else { (b.2 * dx).abs() + (b.3 * dy).abs() }.max(1.0);
                        shade(s, b, 0.0, cov, |x, y| {
                            let (px, py) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                            let t = if g.radial { sqrt(px * px + py * py) / len } else { (px * dx + py * dy) / len + 0.5 };
                            stop_at(&g.stops, t)
                        })
                    }
                    Paint::Image { src, size, wh, pos, off, repeat } => {
                        let Some(img) = images.and_then(|c| c.get(src)) else { return };
                        let (iw, ih) = (img.width as f32 * zoom, img.height as f32 * zoom);
                        let (tw, th) = match size {
                            1 | 2 => {
                                let k = if *size == 1 { (b.2 / iw).max(b.3 / ih) } else { (b.2 / iw).min(b.3 / ih) };
                                (iw * k, ih * k)
                            }
                            3 if wh.0 > 0.0 => (wh.0 * zoom, if wh.1 > 0.0 { wh.1 * zoom } else { wh.0 * zoom * ih / iw }),
                            3 if wh.1 > 0.0 => (wh.1 * zoom * iw / ih, wh.1 * zoom),
                            _ => (iw, ih),
                        };
                        let (tw, th) = (tw.max(1.0), th.max(1.0));
                        let (ox, oy) = (b.0 + (b.2 - tw) * pos.0 + off.0 * zoom, b.1 + (b.3 - th) * pos.1 + off.1 * zoom);
                        shade(s, b, 0.0, cov, |x, y| {
                            let (mut u, mut v) = (x as f32 + 0.5 - ox, y as f32 + 0.5 - oy);
                            if *repeat {
                                u = ((u % tw) + tw) % tw;
                                v = ((v % th) + th) % th;
                            } else if u < 0.0 || v < 0.0 || u >= tw || v >= th {
                                return (0, 0);
                            }
                            let p = img.get(((u / tw * img.width as f32) as u32).min(img.width - 1), ((v / th * img.height as f32) as u32).min(img.height - 1));
                            (p & 0xff_ffff, p >> 24)
                        })
                    }
                }
            }
            Item::Ring { rect, radius, width, color, side } => {
                let b = (tx(rect.x) as f32, ty(rect.y) as f32, rect.w * zoom, rect.h * zoom);
                let (r, w) = (radius * zoom, (width * zoom).max(1.0));
                let inner = (b.0 + w, b.1 + w, b.2 - 2.0 * w, b.3 - 2.0 * w);
                let (cx, cy, hw, hh) = (b.0 + b.2 / 2.0, b.1 + b.3 / 2.0, b.2 / 2.0, b.3 / 2.0);
                // Spicchio del lato: le diagonali del box dividono i quattro lati.
                let on = |x: f32, y: f32| {
                    let (u, v) = ((x - cx) / hw.max(1.0), (y - cy) / hh.max(1.0));
                    match side {
                        1 => v <= -u.abs(),
                        2 => u >= v.abs(),
                        3 => v >= u.abs(),
                        4 => u <= -v.abs(),
                        _ => true,
                    }
                };
                shade(s, b, 0.0, |x, y| if on(x, y) { cover(x, y, b, r, 1.0) - cover(x, y, inner, (r - w).max(0.0), 1.0) } else { 0.0 }, |_, _| (rgb(*color), color.a as u32));
            }
            Item::Shadow { rect, radius, blur, color } => {
                let b = (tx(rect.x) as f32, ty(rect.y) as f32, rect.w * zoom, rect.h * zoom);
                let soft = (blur * zoom).max(1.0);
                shade(s, b, soft / 2.0, |x, y| cover(x, y, b, radius * zoom, soft), |_, _| (rgb(*color), color.a as u32));
            }
            Item::Image { rect, alt, src } => {
                if rect.y > bottom || rect.y + rect.h < top {
                    return;
                }
                let r = GRect::new(tx(rect.x), ty(rect.y), tl(rect.w), tl(rect.h));
                if let Some(img) = src.as_deref().and_then(|u| images?.get(u)) {
                    s.ink = None;
                    s.alpha = 255;
                    s.draw_image(r, img);
                    return;
                }
                // Immagine mancante: come i browser, niente riquadro grigio; solo il testo
                // alternativo (se c'è) dentro una cornice sottile.
                if alt.is_empty() {
                    return;
                }
                set_ink(s, Color { r: 0x99, g: 0x99, b: 0x99, a: 96 });
                s.fill(GRect::new(r.x, r.y, r.w, 1), Tok::T0);
                s.fill(GRect::new(r.x, r.y + r.h - 1, r.w, 1), Tok::T0);
                s.fill(GRect::new(r.x, r.y, 1, r.h), Tok::T0);
                s.fill(GRect::new(r.x + r.w - 1, r.y, 1, r.h), Tok::T0);
                if !alt.is_empty() && r.h >= 10 {
                    let inner = s.clip;
                    s.clip = clip_inter(inner, r);
                    set_ink(s, Color::rgb(0x55, 0x55, 0x55));
                    s.vtext(r.x + 2, r.y + (r.h - (12.0 * zoom) as i32) / 2, (12.0 * zoom) as i32, alt, Tok::T0);
                    s.clip = inner;
                }
            }
        }
    }
}

/// Copertura (0..1) del punto `(x, y)` nel rettangolo `b` (x, y, w, h) con angoli di raggio `r`;
/// il bordo sfuma su `soft` px (1 = antialias, più largo = ombra).
fn cover(x: f32, y: f32, b: (f32, f32, f32, f32), r: f32, soft: f32) -> f32 {
    if b.2 <= 0.0 || b.3 <= 0.0 {
        return 0.0;
    }
    let r = r.min(b.2 / 2.0).min(b.3 / 2.0);
    let qx = (x - b.0 - b.2 / 2.0).abs() - (b.2 / 2.0 - r);
    let qy = (y - b.1 - b.3 / 2.0).abs() - (b.3 / 2.0 - r);
    let d = if qx > 0.0 && qy > 0.0 { sqrt(qx * qx + qy * qy) } else { qx.max(qy) } - r;
    (0.5 - d / soft).clamp(0.0, 1.0)
}

/// Riempie pixel per pixel il box `b` allargato di `pad`: `cov` dà la copertura, `col` colore e alfa.
fn shade(s: &mut RgbSurface, b: (f32, f32, f32, f32), pad: f32, cov: impl Fn(f32, f32) -> f32, mut col: impl FnMut(i32, i32) -> (u32, u32)) {
    let (x0, y0) = ((b.0 - pad) as i32, (b.1 - pad) as i32);
    let g = GRect::new(x0, y0, (b.0 + b.2 + pad) as i32 + 1 - x0, (b.1 + b.3 + pad) as i32 + 1 - y0);
    let c = clip_inter(clip_inter(s.clip, g), GRect::new(0, 0, s.w, s.h));
    for y in c.y..c.y + c.h {
        for x in c.x..c.x + c.w {
            let k = cov(x as f32 + 0.5, y as f32 + 0.5);
            if k <= 0.0 {
                continue;
            }
            let (rgb, a) = col(x, y);
            let a = (a as f32 * k + 0.5) as u32;
            if a >= 255 {
                s.buf[(y * s.w + x) as usize] = rgb;
            } else if a > 0 {
                s.mix(x, y, a, rgb);
            }
        }
    }
}

/// Colore della sfumatura in `t` (0..1) tra le fermate.
fn stop_at(stops: &[(f32, Color)], t: f32) -> (u32, u32) {
    let Some(&(p0, c0)) = stops.first() else { return (0, 0) };
    if t <= p0 {
        return (rgb(c0), c0.a as u32);
    }
    for w in stops.windows(2) {
        let ((pa, a), (pb, b)) = (w[0], w[1]);
        if t <= pb {
            let k = if pb > pa { (t - pa) / (pb - pa) } else { 1.0 };
            let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * k + 0.5) as u32;
            return (l(a.r, b.r) << 16 | l(a.g, b.g) << 8 | l(a.b, b.b), l(a.a, b.a));
        }
    }
    let c = stops[stops.len() - 1].1;
    (rgb(c), c.a as u32)
}

fn clip_inter(a: GRect, b: GRect) -> GRect {
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = (a.x + a.w).min(b.x + b.w);
    let y1 = (a.y + a.h).min(b.y + b.h);
    GRect::new(x0, y0, (x1 - x0).max(0), (y1 - y0).max(0))
}

/// Livello aperto nel disegno: area di partenza e d'arrivo, matrice attorno a `o`, sfondo salvato
/// e, dopo la prima passata, il disegno su nero.
struct Layer {
    open: usize,
    plain: bool,
    src: GRect,
    dst: GRect,
    m: [f32; 4],
    o: (f32, f32),
    filter: Option<web::css::cascade::Filter>,
    bg: alloc::vec::Vec<u32>,
    black: alloc::vec::Vec<u32>,
    clip: GRect,
}

/// Indice della chiusura del livello aperto prima di `k`.
fn close_of(all: &[(&Item, f32)], k: usize) -> usize {
    let mut depth = 1;
    for (j, (it, _)) in all.iter().enumerate().skip(k) {
        match it {
            Item::Layer { spec: Some(_) } => depth += 1,
            Item::Layer { spec: None } => {
                depth -= 1;
                if depth == 0 {
                    return j;
                }
            }
            _ => {}
        }
    }
    all.len()
}

/// Riquadro che contiene `r` trasformato da `m` attorno a `o`.
fn bbox(r: GRect, m: [f32; 4], o: (f32, f32)) -> GRect {
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for (x, y) in [(r.x, r.y), (r.x + r.w, r.y), (r.x, r.y + r.h), (r.x + r.w, r.y + r.h)] {
        let (u, v) = (x as f32 - o.0, y as f32 - o.1);
        let (px, py) = (o.0 + m[0] * u + m[2] * v, o.1 + m[1] * u + m[3] * v);
        (x0, y0, x1, y1) = (x0.min(px), y0.min(py), x1.max(px), y1.max(py));
    }
    GRect::new(x0 as i32 - 1, y0 as i32 - 1, (x1 - x0) as i32 + 3, (y1 - y0) as i32 + 3)
}

fn grab(s: &RgbSurface, r: GRect) -> alloc::vec::Vec<u32> {
    (r.y..r.y + r.h).flat_map(|y| (r.x..r.x + r.w).map(move |x| (x, y))).map(|(x, y)| s.pixel(x, y)).collect()
}

fn paint_rect(s: &mut RgbSurface, r: GRect, c: u32) {
    for y in r.y..r.y + r.h {
        let i = (y * s.w + r.x) as usize;
        s.buf[i..i + r.w as usize].fill(c);
    }
}

/// Ricava il livello dalle due passate (nero e bianco), applica i filtri e lo posa trasformato.
fn composite(s: &mut RgbSurface, l: &Layer, zoom: f32) {
    let (w, h) = (l.src.w as usize, l.src.h as usize);
    // Premoltiplicato: colore su nero = c·a, differenza tra bianco e nero = 1 - a.
    let mut px: alloc::vec::Vec<[f32; 4]> = l.black.iter().zip(grab(s, l.src)).map(|(&b, wh)| {
        let ch = |v: u32, s: u32| ((v >> s) & 255) as f32;
        let a = 1.0 - ((ch(wh, 16) - ch(b, 16)) + (ch(wh, 8) - ch(b, 8)) + (ch(wh, 0) - ch(b, 0))) / 765.0;
        [ch(b, 16), ch(b, 8), ch(b, 0), a.clamp(0.0, 1.0) * 255.0]
    }).collect();
    // Rimette lo sfondo sotto il livello.
    for (j, row) in l.bg.chunks(w).enumerate() {
        let i = ((l.src.y + j as i32) * s.w + l.src.x) as usize;
        s.buf[i..i + w].copy_from_slice(row);
    }
    if let Some(f) = l.filter {
        let r = (f.blur * zoom) as usize;
        if r > 0 {
            blur(&mut px, w, h, r);
        }
        for p in px.iter_mut().filter(|p| p[3] > 0.0) {
            let a = p[3] / 255.0;
            let [mut r, mut g, mut b] = [p[0] / a, p[1] / a, p[2] / a];
            let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            let mix = |c: f32, t: f32, k: f32| c + (t - c) * k;
            (r, g, b) = (mix(r, y, f.gray), mix(g, y, f.gray), mix(b, y, f.gray));
            (r, g, b) = (y + (r - y) * f.saturate, y + (g - y) * f.saturate, y + (b - y) * f.saturate);
            let (sr, sg, sb) = (0.393 * r + 0.769 * g + 0.189 * b, 0.349 * r + 0.686 * g + 0.168 * b, 0.272 * r + 0.534 * g + 0.131 * b);
            (r, g, b) = (mix(r, sr, f.sepia), mix(g, sg, f.sepia), mix(b, sb, f.sepia));
            (r, g, b) = (mix(r, 255.0 - r, f.invert), mix(g, 255.0 - g, f.invert), mix(b, 255.0 - b, f.invert));
            let c = |v: f32| ((v * f.bright - 127.5) * f.contrast + 127.5).clamp(0.0, 255.0) * a;
            (p[0], p[1], p[2]) = (c(r), c(g), c(b));
        }
    }
    // Ogni pixel d'arrivo torna indietro con la matrice inversa (campionamento bilineare).
    let m = l.m;
    let det = m[0] * m[3] - m[1] * m[2];
    let inv = [m[3] / det, -m[1] / det, -m[2] / det, m[0] / det];
    let d = clip_inter(l.dst, l.clip);
    let at = |x: i32, y: i32| if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 { [0.0; 4] } else { px[y as usize * w + x as usize] };
    for y in d.y..d.y + d.h {
        for x in d.x..d.x + d.w {
            let (u, v) = (x as f32 + 0.5 - l.o.0, y as f32 + 0.5 - l.o.1);
            let (sx, sy) = (l.o.0 + inv[0] * u + inv[2] * v - l.src.x as f32 - 0.5, l.o.1 + inv[1] * u + inv[3] * v - l.src.y as f32 - 0.5);
            if sx < -1.0 || sy < -1.0 || sx > w as f32 || sy > h as f32 {
                continue;
            }
            let (ix, iy) = (if sx < 0.0 { -1 } else { sx as i32 }, if sy < 0.0 { -1 } else { sy as i32 });
            let (fx, fy) = (sx - ix as f32, sy - iy as f32);
            let (p00, p10, p01, p11) = (at(ix, iy), at(ix + 1, iy), at(ix, iy + 1), at(ix + 1, iy + 1));
            let q = |c: usize| (p00[c] * (1.0 - fx) + p10[c] * fx) * (1.0 - fy) + (p01[c] * (1.0 - fx) + p11[c] * fx) * fy;
            let a = q(3);
            if a < 0.5 {
                continue;
            }
            let k = 255.0 / a;
            let c = |v: f32| ((v * k).clamp(0.0, 255.0)) as u32;
            s.mix(x, y, a as u32, c(q(0)) << 16 | c(q(1)) << 8 | c(q(2)));
        }
    }
}

/// Sfocatura: tre passate di media mobile per riga e per colonna (quasi gaussiana).
fn blur(px: &mut [[f32; 4]], w: usize, h: usize, r: usize) {
    let mut tmp = alloc::vec![[0.0f32; 4]; w.max(h)];
    for _ in 0..3 {
        // Righe (passo 1), poi colonne (passo w).
        for (n, len, rows) in [(h, w, true), (w, h, false)] {
            for line in 0..n {
                let (base, stride) = if rows { (line * w, 1) } else { (line, w) };
                let get = |i: usize| px[base + i * stride];
                let mut acc = [0.0f32; 4];
                let win = (2 * r + 1) as f32;
                for i in 0..=r.min(len - 1) {
                    let p = get(i);
                    (0..4).for_each(|c| acc[c] += p[c]);
                }
                for i in 0..len {
                    tmp[i] = acc.map(|v| v / win);
                    if i + r + 1 < len {
                        let p = get(i + r + 1);
                        (0..4).for_each(|c| acc[c] += p[c]);
                    }
                    if i >= r {
                        let p = get(i - r);
                        (0..4).for_each(|c| acc[c] -= p[c]);
                    }
                }
                for i in 0..len {
                    px[base + i * stride] = tmp[i];
                }
            }
        }
    }
}
