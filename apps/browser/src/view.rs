//! Disegno della display list di una pagina nell'area del contenuto, con scorrimento.
//! Le coordinate della pagina sono px CSS; `zoom` converte in px dello schermo.

use crate::surface::RgbSurface;
use haiku_gui::layout::Rect as GRect;
use haiku_gui::render::Canvas;
use haiku_gui::Tok;
use web::css::values::Color;
use web::image::ImageCache;
use web::layout::{BulletKind, Item, Page};

fn rgb(c: Color) -> u32 {
    (c.r as u32) << 16 | (c.g as u32) << 8 | c.b as u32
}

fn set_ink(s: &mut RgbSurface, c: Color) {
    s.ink = Some(rgb(c));
    s.alpha = c.a;
}

/// Disegna `page` in `area` (px dello schermo) a partire da `scroll` (px CSS) con fattore `zoom`.
pub fn paint_page(s: &mut RgbSurface, page: &Page, images: Option<&ImageCache>, area: GRect, scroll: f32, zoom: f32) {
    let saved_clip = s.clip;
    s.clip = area;
    let tx = |x: f32| area.x + crate::rnd(x * zoom);
    let ty = |y: f32| area.y + crate::rnd((y - scroll) * zoom);
    let tl = |v: f32| (crate::rnd(v * zoom)).max(1);
    set_ink(s, page.background);
    s.fill(area, Tok::T1);
    // Prima il flusso, poi i box fissi e appiccicosi spostati per lo scorrimento.
    let pinned = page.pins.iter().flat_map(|p| {
        let d = p.dy(scroll);
        p.items.iter().map(move |i| (i, d))
    });
    let mut clips: alloc::vec::Vec<GRect> = alloc::vec::Vec::new();
    for (it, d) in page.items.iter().map(|i| (i, 0.0)).chain(pinned) {
        let (top, bottom) = (scroll - d, scroll - d + area.h as f32 / zoom);
        let ty = |y: f32| area.y + crate::rnd((y + d - scroll) * zoom);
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
                    continue;
                }
                set_ink(s, *color);
                // Bordi sottili: almeno un pixel, mai spariti per arrotondamento.
                let (x0, y0) = (tx(rect.x), ty(rect.y));
                let x1 = tx(rect.x + rect.w).max(x0 + 1);
                let y1 = ty(rect.y + rect.h).max(y0 + 1);
                s.fill(GRect::new(x0, y0, x1 - x0, y1 - y0), Tok::T0);
            }
            Item::Text { x, y, w, text, color, size, bold, underline, strike, mono, .. } => {
                if *y > bottom || *y + size * 1.3 < top {
                    continue;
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
                    s.vtext(sx, sy, px, text, Tok::T0);
                    if *bold {
                        // Grassetto sintetico: seconda passata spostata di un pixel.
                        s.vtext(sx + 1, sy, px, text, Tok::T0);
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
            Item::Image { rect, alt, src } => {
                if rect.y > bottom || rect.y + rect.h < top {
                    continue;
                }
                let r = GRect::new(tx(rect.x), ty(rect.y), tl(rect.w), tl(rect.h));
                if let Some(img) = src.as_deref().and_then(|u| images?.get(u)) {
                    s.ink = None;
                    s.alpha = 255;
                    s.draw_image(r, img);
                    continue;
                }
                // Segnaposto: riquadro grigio chiaro con bordo e testo alternativo.
                set_ink(s, Color::rgb(0xe4, 0xe4, 0xe4));
                s.fill(r, Tok::T0);
                set_ink(s, Color::rgb(0x99, 0x99, 0x99));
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
    s.ink = None;
    s.alpha = 255;
    s.clip = saved_clip;
}

fn clip_inter(a: GRect, b: GRect) -> GRect {
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = (a.x + a.w).min(b.x + b.w);
    let y1 = (a.y + a.h).min(b.y + b.h);
    GRect::new(x0, y0, (x1 - x0).max(0), (y1 - y0).max(0))
}
