//! Disegno della display list di una pagina nell'area del contenuto: gruppi (ritagli, box fissi,
//! riquadri che scorrono, livelli), animazioni, testo. Le coordinate della pagina sono px CSS.

use crate::faces::Faces;
use crate::rnd;
use crate::sheet::{blur_px, ceil, lerp, meet, over, premul, resize, scale, Corner, Cut, Grad, Ink, Round, Shape, Sheet, Side, Soft, Tiled};
use crate::surface::RgbSurface;
use alloc::collections::BTreeMap;
use alloc::rc::Rc;
use alloc::vec::Vec;
use haiku_gui::layout::Rect;
use web::css::cascade::{mul, rotation, Filter};
use web::css::values::Color;
use web::image::{svg::sqrt, Image, ImageCache};
use web::layout::{BulletKind, Face, Item, LayerSpec, Page, Paint, Radii, Scroller, View};
use web::raster::{Mask, Raster};

/// Tetti delle cose tenute da parte fra un disegno e l'altro.
const MAX_GLYPHS: usize = 4 << 20;
const MAX_IMAGES: usize = 8 << 20;
/// Oltre questi pixel un'immagine ingrandita si legge dall'originale, senza farne una copia.
const MAX_SCALED: i64 = 4 << 20;

/// Disegna le pagine e tiene pronti glifi, angoli, ombre e immagini già ridimensionate.
#[derive(Default)]
pub struct Painter {
    pub faces: Faces,
    glyphs: BTreeMap<(u32, u32, u32), (Mask, f32)>,
    glyph_bytes: usize,
    corners: Vec<((u32, u32), Rc<Corner>)>,
    softs: Vec<([u32; 11], Rc<Soft>)>,
    images: Vec<((u32, i32, i32), Rc<Vec<u32>>)>,
}

/// Dalla pagina al dispositivo.
#[derive(Clone, Copy)]
struct Map {
    z: f32,
    x: f32,
    y: f32,
}

impl Map {
    /// Riquadro con i bordi sui pixel interi.
    fn rect(&self, r: &web::layout::Rect) -> Rect {
        let (x, y) = (rnd(r.x * self.z + self.x), rnd(r.y * self.z + self.y));
        Rect::new(x, y, rnd(r.right() * self.z + self.x) - x, rnd(r.bottom() * self.z + self.y) - y)
    }

    fn shift(self, dx: i32, dy: i32) -> Map {
        Map { x: self.x + dx as f32, y: self.y + dy as f32, ..self }
    }
}

#[derive(Clone, Copy)]
struct St<'c> {
    map: Map,
    cut: Cut<'c>,
}

struct Run<'p> {
    p: &'p mut Painter,
    page: &'p Page,
    images: Option<&'p ImageCache>,
    view: &'p View<'p>,
    t: f32,
}

fn empty(r: Rect) -> bool {
    r.w <= 0 || r.h <= 0
}

fn grow(r: Rect, by: i32) -> Rect {
    Rect::new(r.x - by, r.y - by, r.w + 2 * by, r.h + 2 * by)
}

impl Painter {
    pub fn new(faces: Faces) -> Painter {
        Painter { faces, ..Default::default() }
    }

    /// Disegna `page` in `area` (px dello schermo) vista da `view`, con `zoom` px dello schermo per
    /// px CSS e le animazioni al tempo `t` (ms dal caricamento).
    #[allow(clippy::too_many_arguments)]
    pub fn page(&mut self, s: &mut RgbSurface, page: &Page, images: Option<&ImageCache>, area: Rect, view: &View, zoom: f32, t: f32) {
        let r = Rect::new(0, 0, s.w, s.h);
        let cut = Cut { r: meet(area, r), round: None };
        let mut sheet = Sheet { px: s.buf, stride: s.w, r };
        sheet.rect(&cut, cut.r, over(0xffff_ffff, premul(page.background)));
        let map = Map { z: zoom, x: area.x as f32, y: area.y as f32 }.shift(0, -rnd(view.scroll * zoom));
        Run { p: self, page, images, view, t }.group(&mut sheet, 0, St { map, cut });
        if self.glyph_bytes > MAX_GLYPHS {
            self.glyphs.clear();
            self.glyph_bytes = 0;
        }
    }

    fn corner(&mut self, rx: f32, ry: f32) -> Option<Rc<Corner>> {
        if rx < 0.3 || ry < 0.3 {
            return None;
        }
        let key = ((rx * 8.0) as u32, (ry * 8.0) as u32);
        if let Some(c) = self.corners.iter().find(|c| c.0 == key) {
            return Some(c.1.clone());
        }
        if self.corners.len() >= 64 {
            self.corners.clear();
        }
        let c = Rc::new(Corner::new(rx.min(2048.0), ry.min(2048.0)));
        self.corners.push((key, c.clone()));
        Some(c)
    }

    fn rounded(&mut self, r: Rect, radii: [(f32, f32); 4]) -> Shape {
        Shape { r, c: radii.map(|(x, y)| self.corner(x, y)) }
    }

    /// Copia di `img` premoltiplicata a `w`×`h` px; `None` se conviene leggere dall'originale.
    fn scaled(&mut self, id: u32, img: &Image, w: i32, h: i32) -> (Rc<Vec<u32>>, i32, i32) {
        let (iw, ih) = (img.width as i32, img.height as i32);
        let (w, h) = if w as i64 * h as i64 > MAX_SCALED { (iw, ih) } else { (w, h) };
        let key = (id, w, h);
        if let Some(i) = self.images.iter().position(|i| i.0 == key) {
            // In fondo l'ultima usata: le più vecchie si buttano per prime.
            let e = self.images.remove(i);
            self.images.push(e.clone());
            return (e.1, w, h);
        }
        let px: Vec<u32> = img.pixels.iter().map(|p| scale(p | 0xff00_0000, p >> 24)).collect();
        let px = Rc::new(if (w, h) == (iw, ih) { px } else { resize(&px, iw as usize, w as usize, h as usize) });
        self.images.push((key, px.clone()));
        while self.images.len() > 1 && self.images.iter().map(|i| i.1.len()).sum::<usize>() > MAX_IMAGES {
            self.images.remove(0);
        }
        (px, w, h)
    }
}

impl<'p> Run<'p> {
    /// Disegna da `k` alla chiusura del gruppo; restituisce il primo comando dopo.
    fn group(&mut self, sh: &mut Sheet, mut k: usize, st: St) -> usize {
        let page = self.page;
        while let Some(it) = page.items.get(k) {
            k += 1;
            match it {
                Item::Clip { rect: None } | Item::Layer { spec: None } | Item::Pin { pin: None } | Item::Scroll { id: None } => return k,
                Item::Clip { rect: Some((r, radius)) } => {
                    let s = self.shape(&st.map, r, radius);
                    let r = meet(st.cut.r, s.r);
                    k = if empty(r) {
                        self.skip(k)
                    } else if s.square() {
                        self.group(sh, k, St { cut: Cut { r, ..st.cut }, ..st })
                    } else {
                        let round = Round { shape: s, up: st.cut.round };
                        self.group(sh, k, St { map: st.map, cut: Cut { r, round: Some(&round) } })
                    };
                }
                Item::Pin { pin: Some(i) } => {
                    let dy = rnd(page.pin_dy(*i, self.view) * st.map.z);
                    k = self.group(sh, k, St { map: st.map.shift(0, dy), ..st });
                }
                Item::Scroll { id: Some(i) } => {
                    let s = &page.scrollers[*i as usize];
                    let (x, y) = self.view.of(s);
                    let r = meet(st.cut.r, st.map.rect(&s.rect));
                    k = if empty(r) {
                        self.skip(k)
                    } else {
                        self.group(sh, k, St { map: st.map.shift(-rnd(x * st.map.z), -rnd(y * st.map.z)), cut: Cut { r, ..st.cut } })
                    };
                    if s.bars {
                        self.thumbs(sh, &st, s, (x, y));
                    }
                }
                Item::Layer { spec: Some(l) } => k = self.layer(sh, k, &st, l),
                _ => self.item(sh, &st, it),
            }
        }
        k
    }

    /// Primo comando dopo la chiusura del gruppo aperto prima di `k`.
    fn skip(&self, k: usize) -> usize {
        let mut depth = 1;
        for (i, it) in self.page.items.iter().enumerate().skip(k) {
            match it {
                Item::Clip { rect: None } | Item::Layer { spec: None } | Item::Pin { pin: None } | Item::Scroll { id: None } => depth -= 1,
                Item::Clip { .. } | Item::Layer { .. } | Item::Pin { .. } | Item::Scroll { .. } => depth += 1,
                _ => {}
            }
            if depth == 0 {
                return i + 1;
            }
        }
        self.page.items.len()
    }

    /// Livello: la parte dritta della trasformazione cambia solo le misure, il resto (rotazioni,
    /// filtri, trasparenza) passa da un foglio a parte.
    fn layer(&mut self, sh: &mut Sheet, k: usize, st: &St, l: &LayerSpec) -> usize {
        let (opacity, dx, dy) = l.anim.as_ref().map_or((l.opacity, 0.0, 0.0), |a| a.at(self.t).unwrap_or(a.base));
        let mut m = l.m;
        if let Some((r, s)) = l.anim.as_ref().and_then(|a| a.spin_at(self.t)) {
            m = mul(m, mul(rotation(r), [s, 0.0, 0.0, s]));
        }
        let z = st.map.z;
        let o = ((l.origin.0 + dx) * z + st.map.x, (l.origin.1 + dy) * z + st.map.y);
        let det = m[0] * m[3] - m[1] * m[2];
        let op = (opacity.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
        if op == 0 || det.abs() < 1e-5 {
            return self.skip(k);
        }
        // Scala del disegno: la più grande dei due assi, così la rotazione non sgrana.
        let by = sqrt(m[0] * m[0] + m[1] * m[1]).max(sqrt(m[2] * m[2] + m[3] * m[3])).min(4.0);
        // Una sfocatura larga si fa in piccolo e si ingrandisce: il dettaglio non c'è più.
        let filter = l.filter.as_ref();
        let by = by * filter.map_or(1.0, |f| (6.0 / (f.blur * z * by).max(6.0)).max(0.05));
        let m = m.map(|v| v / by);
        let map = Map { z: z * by, x: o.0 - l.origin.0 * z * by, y: o.1 - l.origin.1 * z * by };
        let straight = m.iter().zip([1.0, 0.0, 0.0, 1.0]).all(|(a, b)| (a - b).abs() < 1e-3);
        if straight && filter.is_none() && op == 255 && l.mask.is_empty() {
            return self.group(sh, k, St { map, cut: st.cut });
        }
        let halo = filter.map_or(0, |f| ceil(f.blur * map.z * 3.0));
        let area = grow(map.rect(&l.bounds), 1 + halo);
        let det = m[0] * m[3] - m[1] * m[2];
        let inv = [m[3] / det, -m[1] / det, -m[2] / det, m[0] / det];
        let seen = if straight { st.cut.r } else { bbox(st.cut.r, inv, o) };
        let r = meet(area, grow(seen, halo));
        if empty(r) {
            return self.skip(k);
        }
        let mut px = alloc::vec![0u32; (r.w * r.h) as usize];
        let k = self.group(&mut Sheet { px: &mut px, stride: r.w, r }, k, St { map, cut: Cut { r, round: None } });
        if let Some(f) = filter {
            blur_px(&mut px, r.w as usize, r.h as usize, f.blur * map.z);
            tones(&mut px, f);
        }
        if !l.mask.is_empty() {
            self.mask(&mut px, r, &map, &l.mask);
        }
        if straight {
            for y in r.y..r.y + r.h {
                let row = &px[((y - r.y) * r.w) as usize..];
                sh.span(&st.cut, y, r.x, r.x + r.w, |x| scale(row[(x - r.x) as usize], op));
            }
        } else {
            turned(sh, &st.cut, &px, r, m, inv, o, op);
        }
        k
    }

    /// Lascia nel foglio solo ciò che la maschera copre; gli strati si uniscono dal fondo.
    fn mask(&mut self, px: &mut [u32], r: Rect, map: &Map, layers: &[(web::layout::Rect, Paint, u8)]) {
        let (mut all, mut one) = (alloc::vec![0u8; px.len()], alloc::vec![0u32; px.len()]);
        for (i, (rect, paint, op)) in layers.iter().enumerate().rev() {
            one.fill(0);
            let q = map.rect(rect);
            if let Some(ink) = self.ink(paint, map, q) {
                Sheet { px: &mut one, stride: r.w, r }.fill(&Cut { r, round: None }, &Shape::plain(q), &ink);
            }
            let op = if i + 1 == layers.len() { 0 } else { *op };
            for (a, p) in all.iter_mut().zip(&one) {
                let (x, y) = (p >> 24, *a as u32);
                let m = |a: u32, b: u32| (a * b + 127) / 255;
                *a = match op {
                    0 => x + y - m(x, y),
                    1 => m(x, 255 - y),
                    2 => m(x, y),
                    _ => m(x, 255 - y) + m(y, 255 - x),
                } as u8;
            }
        }
        px.iter_mut().zip(&all).for_each(|(p, a)| *p = scale(*p, *a as u32));
    }

    fn shape(&mut self, map: &Map, r: &web::layout::Rect, radius: &Radii) -> Shape {
        let b = map.rect(r);
        self.p.rounded(b, radius.map(|v| (v.0 * map.z, v.1 * map.z)))
    }

    fn item(&mut self, sh: &mut Sheet, st: &St, it: &Item) {
        let (map, cut) = (&st.map, &st.cut);
        match it {
            Item::Rect { rect, color } => {
                let mut r = map.rect(rect);
                // I fili sottili non spariscono mai per arrotondamento.
                (r.w, r.h) = (r.w.max((rect.w > 0.0) as i32), r.h.max((rect.h > 0.0) as i32));
                sh.rect(cut, r, premul(*color));
            }
            Item::Fill { rect, radius, paint } => {
                let r = map.rect(rect);
                if empty(meet(r, cut.r)) {
                    return;
                }
                let s = self.shape(map, rect, radius);
                if let Some(ink) = self.ink(paint, map, r) {
                    sh.fill(cut, &s, &ink);
                }
            }
            Item::Image { rect, at, radius, src, .. } => {
                if empty(meet(map.rect(rect), cut.r)) {
                    return;
                }
                let s = self.shape(map, rect, radius);
                if let Some(ink) = src.as_deref().and_then(|u| self.tiled(u, map.rect(at), (false, false))) {
                    sh.fill(cut, &s, &ink);
                }
            }
            Item::Border { rect, radius, width, color, dash } => {
                let r = map.rect(rect);
                if empty(meet(r, cut.r)) || width.iter().zip(color).all(|(w, c)| *w <= 0.0 || c.a == 0) {
                    return;
                }
                let w = width.map(|w| if w > 0.0 { ((w * map.z + 0.01) as i32).max(1) } else { 0 });
                let out = self.shape(map, rect, radius);
                let inn = Rect::new(r.x + w[3], r.y + w[0], (r.w - w[1] - w[3]).max(0), (r.h - w[0] - w[2]).max(0));
                let c = |i: usize, side: usize, top: usize| (radius[i].0 * map.z - w[side] as f32, radius[i].1 * map.z - w[top] as f32);
                let inn = self.p.rounded(inn, [c(0, 3, 0), c(1, 1, 0), c(2, 1, 2), c(3, 3, 2)]);
                sh.border(cut, &out, &inn, core::array::from_fn(|i| Side { c: premul(color[i]), dash: dash[i] }));
            }
            Item::Shadow { rect, radius, blur, color, inset, cut: (hole, hole_radius) } => {
                let r = map.rect(rect);
                let b = blur * map.z;
                let pad = ceil(b * 1.5);
                if empty(meet(if *inset { map.rect(hole) } else { grow(r, pad) }, cut.r)) || color.a == 0 {
                    return;
                }
                let s = self.shape(map, rect, radius);
                // Basta sfocare gli angoli: lati e centro si ripetono.
                let core = 2 * (pad + radius.iter().fold(0, |m, v| m.max(ceil(v.0.max(v.1) * map.z)))) + 2;
                let small = Shape { r: Rect::new(0, 0, r.w.clamp(0, core), r.h.clamp(0, core)), c: s.c };
                let q = |v: f32| (v * 8.0) as u32;
                let mut key = [0; 11];
                key[..3].copy_from_slice(&[small.r.w as u32, small.r.h as u32, q(b)]);
                key[3..].iter_mut().zip(radius.iter().flat_map(|v| [v.0, v.1])).for_each(|(k, v)| *k = q(v * map.z));
                let m = match self.p.softs.iter().find(|s| s.0 == key) {
                    Some(m) => m.1.clone(),
                    None => {
                        if self.p.softs.len() >= 32 {
                            self.p.softs.remove(0);
                        }
                        let m = Rc::new(Soft::new(&small, b));
                        self.p.softs.push((key, m.clone()));
                        m
                    }
                };
                let hole = self.shape(map, hole, hole_radius);
                sh.shadow(cut, &m, r, premul(*color), *inset, &hole);
            }
            Item::Text { .. } => self.text(sh, st, it),
            Item::Bullet { x, y, size, kind, color } => {
                let r = map.rect(&web::layout::Rect::new(*x, *y, *size, *size));
                let (d, ink) = (r.w.max(1), Ink::Flat(premul(*color)));
                let r = Rect::new(r.x, r.y, d, d);
                let round = [(d as f32 / 2.0, d as f32 / 2.0); 4];
                match kind {
                    BulletKind::Square => sh.fill(cut, &Shape::plain(r), &ink),
                    BulletKind::Disc => sh.fill(cut, &self.p.rounded(r, round), &ink),
                    BulletKind::Circle => {
                        let w = (d / 7).max(1);
                        let out = self.p.rounded(r, round);
                        let inn = self.p.rounded(grow(r, -w), round.map(|v| (v.0 - w as f32, v.1 - w as f32)));
                        sh.border(cut, &out, &inn, [Side { c: premul(*color), dash: 0 }; 4]);
                    }
                    BulletKind::Right | BulletKind::Down => {
                        let f = d as f32;
                        let p = if *kind == BulletKind::Down { [(0.0, 0.2), (1.0, 0.2), (0.5, 0.85)] } else { [(0.2, 0.0), (0.85, 0.5), (0.2, 1.0)] };
                        let mut m = Raster::new(d as usize + 1, d as usize + 1);
                        for i in 0..3 {
                            let (a, b) = (p[i], p[(i + 1) % 3]);
                            m.line(a.0 * f, a.1 * f, b.0 * f, b.1 * f);
                        }
                        sh.stamp(cut, &m.mask(0, 0), r.x, r.y, &ink);
                    }
                }
            }
            _ => {}
        }
    }

    /// Che cosa riempie: colore, sfumatura o immagine. `r` è il riquadro nel dispositivo.
    fn ink(&mut self, paint: &Paint, map: &Map, r: Rect) -> Option<Ink> {
        Some(match paint {
            Paint::Color(c) => Ink::Flat(premul(*c)),
            Paint::Gradient(g) => Ink::Grad(Grad::new(g, r, map.z, (map.x, map.y))),
            Paint::Image { src, tile, repeat } => return self.tiled(src, tile_of(map, tile), *repeat),
        })
    }

    fn tiled(&mut self, src: &str, tile: Rect, repeat: (bool, bool)) -> Option<Ink> {
        let (id, img) = self.images?.find(src)?;
        if empty(tile) || img.width == 0 || img.height == 0 {
            return None;
        }
        let (px, w, h) = self.p.scaled(id, img, tile.w, tile.h);
        Some(Ink::Image(Tiled { px, w, h, tile, repeat }))
    }

    fn text(&mut self, sh: &mut Sheet, st: &St, it: &Item) {
        let Item::Text { x, y, w, text, color, size, face, base, underline, strike, line, gap, fill } = it else { return };
        let (map, cut) = (&st.map, &st.cut);
        let px = size * map.z;
        let by = rnd((y + base) * map.z + map.y);
        let em = ceil(px);
        if by + em < cut.r.y || by - 2 * em > cut.r.y + cut.r.h || px < 0.5 {
            return;
        }
        let ink = match fill.as_deref() {
            Some((r, p)) => self.ink(p, map, map.rect(r)).unwrap_or(Ink::Flat(0)),
            None => Ink::Flat(premul(*color)),
        };
        let (x0, x1) = (rnd(x * map.z + map.x), rnd((x + w) * map.z + map.x));
        let thick = (rnd(px / 16.0)).max(1);
        if *underline {
            sh.rect(cut, Rect::new(x0, by + rnd(px * 0.1).max(1), x1 - x0, thick), premul(*line));
        }
        if !matches!(ink, Ink::Flat(c) if c >> 24 == 0) {
            let mut pen = x * map.z + map.x;
            for c in text.chars() {
                // La penna si ferma ogni quarto di pixel: basta per spaziature regolari.
                let q = crate::rnd(pen * 4.0);
                let (m, adv) = self.p.glyph(self.images, c, *face, px, (q & 3) as u32);
                if pen < (cut.r.x + cut.r.w) as f32 {
                    sh.stamp(cut, m, (q >> 2) + m.ox, by + m.oy, &ink);
                }
                pen += (adv * size + gap.0 + if c == ' ' || c == '\u{a0}' { gap.1 } else { 0.0 }) * map.z;
            }
        }
        if *strike {
            sh.rect(cut, Rect::new(x0, by - rnd(px * 0.29), x1 - x0, thick), premul(*line));
        }
    }

    /// Barre sottili dei riquadri che scorrono, sopra il contenuto.
    fn thumbs(&mut self, sh: &mut Sheet, st: &St, s: &Scroller, at: (f32, f32)) {
        let (r, m, z) = (st.map.rect(&s.rect), s.max(), st.map.z);
        let w = rnd(6.0 * z).max(3);
        let bar = |side: i32, whole: f32, max: f32, at: f32| {
            let len = rnd(side as f32 * side as f32 / (whole * z).max(1.0)).max(4 * w).min(side);
            (rnd((side - len) as f32 * at / max), len)
        };
        let ink = Ink::Flat(premul(Color { r: 110, g: 110, b: 115, a: 150 }));
        let round = [(w as f32 / 2.0, w as f32 / 2.0); 4];
        if s.axes.1 && m.1 > 0.5 {
            let (y, len) = bar(r.h, s.content.1, m.1, at.1);
            let b = self.p.rounded(Rect::new(r.x + r.w - w - 2, r.y + y, w, len), round);
            sh.fill(&st.cut, &b, &ink);
        }
        if s.axes.0 && m.0 > 0.5 {
            let (x, len) = bar(r.w, s.content.0, m.0, at.0);
            let b = self.p.rounded(Rect::new(r.x + x, r.y + r.h - w - 2, len, w), round);
            sh.fill(&st.cut, &b, &ink);
        }
    }
}

impl Painter {
    /// Maschera e avanzo (em) di `c`, con la penna a `phase` quarti di pixel.
    fn glyph(&mut self, images: Option<&ImageCache>, c: char, face: Face, px: f32, phase: u32) -> (&Mask, f32) {
        let web = images.and_then(|i| i.fonts.get((face.web as usize).wrapping_sub(1)));
        // I byte dell'indice delle tabelle (con le somme di controllo) distinguono un carattere web.
        let id = web.map_or(0, |f| f.data.iter().take(256).fold(0x811c_9dc5u32, |h, b| (h ^ *b as u32).wrapping_mul(0x0100_0193)) | 1);
        let key = (id, c as u32 | (face.kind as u32) << 21 | (face.weight as u32) << 23 | (face.italic as u32) << 27, (px * 16.0) as u32 * 4 + phase);
        if !self.glyphs.contains_key(&key) {
            let sign = self.faces.sign(c, face, web.map(|f| f.data.as_slice()), web.map_or((400, false), |f| (f.drawn(), f.italic)));
            let g = sign.map_or((Mask::default(), 0.5), |s| (s.mask(px, phase as f32 / 4.0), s.adv));
            self.glyph_bytes += g.0.a.len() + 64;
            self.glyphs.insert(key, g);
        }
        let g = &self.glyphs[&key];
        (&g.0, g.1)
    }
}

/// Mattonella: posizione e misura arrotondate da sole, così le ripetizioni sono tutte uguali.
fn tile_of(map: &Map, t: &web::layout::Rect) -> Rect {
    Rect::new(rnd(t.x * map.z + map.x), rnd(t.y * map.z + map.y), rnd(t.w * map.z).max(1), rnd(t.h * map.z).max(1))
}

/// Riquadro che contiene `r` trasformato da `m` attorno a `o`.
fn bbox(r: Rect, m: [f32; 4], o: (f32, f32)) -> Rect {
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for (x, y) in [(r.x, r.y), (r.x + r.w, r.y), (r.x, r.y + r.h), (r.x + r.w, r.y + r.h)] {
        let (u, v) = (x as f32 - o.0, y as f32 - o.1);
        let (px, py) = (o.0 + m[0] * u + m[2] * v, o.1 + m[1] * u + m[3] * v);
        (x0, y0, x1, y1) = (x0.min(px), y0.min(py), x1.max(px), y1.max(py));
    }
    Rect::new(x0 as i32 - 2, y0 as i32 - 2, (x1 - x0) as i32 + 5, (y1 - y0) as i32 + 5)
}

/// Posa il foglio `px` (riquadro `r`) trasformato da `m` attorno a `o`: ogni pixel d'arrivo torna
/// indietro con `inv` e legge i quattro vicini.
#[allow(clippy::too_many_arguments)]
fn turned(sh: &mut Sheet, cut: &Cut, px: &[u32], r: Rect, m: [f32; 4], inv: [f32; 4], o: (f32, f32), op: u32) {
    let d = meet(bbox(r, m, o), cut.r);
    let get = |x: i32, y: i32| if x < 0 || y < 0 || x >= r.w || y >= r.h { 0 } else { px[(y * r.w + x) as usize] };
    let fix = |v: f32| (v * 65536.0) as i64;
    let step = (fix(inv[0]), fix(inv[1]));
    // Solo ingrandito: ogni riga d'arrivo legge da una riga sola, già mescolata in verticale.
    let level = inv[1].abs() < 1e-6 && inv[2].abs() < 1e-6;
    let mut line = alloc::vec![0u32; if level { r.w as usize + 2 } else { 0 }];
    for y in d.y..d.y + d.h {
        let (u, v) = (d.x as f32 + 0.5 - o.0, y as f32 + 0.5 - o.1);
        let sx = fix(o.0 + inv[0] * u + inv[2] * v - r.x as f32 - 0.5);
        let sy = fix(o.1 + inv[1] * u + inv[3] * v - r.y as f32 - 0.5);
        if level {
            let (iy, fy) = ((sy >> 16) as i32, (sy >> 8 & 255) as u32);
            if iy < -1 || iy >= r.h {
                continue;
            }
            for (x, l) in (-1..).zip(&mut line) {
                *l = lerp(get(x, iy), get(x, iy + 1), fy);
            }
            sh.span(cut, y, d.x, d.x + d.w, |x| {
                let u = sx + (x - d.x) as i64 * step.0;
                match (u >> 16) as i32 + 1 {
                    i if i < 0 || i > r.w => 0,
                    i => scale(lerp(line[i as usize], line[i as usize + 1], (u >> 8 & 255) as u32), op),
                }
            });
            continue;
        }
        sh.span(cut, y, d.x, d.x + d.w, |x| {
            let n = (x - d.x) as i64;
            let (u, v) = (sx + n * step.0, sy + n * step.1);
            let (ix, iy) = ((u >> 16) as i32, (v >> 16) as i32);
            if ix < -1 || iy < -1 || ix >= r.w || iy >= r.h {
                return 0;
            }
            let (fx, fy) = ((u >> 8 & 255) as u32, (v >> 8 & 255) as u32);
            let p = lerp(lerp(get(ix, iy), get(ix + 1, iy), fx), lerp(get(ix, iy + 1), get(ix + 1, iy + 1), fx), fy);
            scale(p, op)
        });
    }
}

/// Filtri di colore di un livello, ridotti a una matrice sola.
fn tones(px: &mut [u32], f: &Filter) {
    const LUM: [f32; 3] = [0.2126, 0.7152, 0.0722];
    const SEPIA: [[f32; 3]; 3] = [[0.393, 0.769, 0.189], [0.349, 0.686, 0.168], [0.272, 0.534, 0.131]];
    const ZERO: [[f32; 3]; 3] = [[0.0; 3]; 3];
    let one = |i: usize, j: usize| if i == j { 1.0 } else { 0.0 };
    let mut m: [[f32; 3]; 3] = core::array::from_fn(|i| core::array::from_fn(|j| one(i, j)));
    let mut o = [0.0f32; 3];
    // Ogni passo tiene `keep` dei colori, prende il resto da `to` e aggiunge `add`.
    for (keep, to, add) in [
        (1.0 - f.gray, [LUM; 3], 0.0),
        (f.saturate, [LUM; 3], 0.0),
        (1.0 - f.sepia, SEPIA, 0.0),
        (1.0 - 2.0 * f.invert, ZERO, f.invert),
        (f.bright, ZERO, 0.0),
        (f.contrast, ZERO, 0.5 - 0.5 * f.contrast),
    ] {
        let t = |i: usize, k: usize| to[i][k] * (1.0 - keep) + one(i, k) * keep;
        let was = (m, o);
        m = core::array::from_fn(|i| core::array::from_fn(|j| (0..3).map(|k| t(i, k) * was.0[k][j]).sum()));
        o = core::array::from_fn(|i| (0..3).map(|k| t(i, k) * was.1[k]).sum::<f32>() + add);
    }
    if m.iter().flatten().enumerate().all(|(i, v)| (v - one(i / 3, i % 3)).abs() < 1e-3) && o.iter().all(|v| v.abs() < 1e-3) {
        return;
    }
    let k = m.map(|r| r.map(|v| (v * 65536.0) as i64));
    let o = o.map(|v| (v * 65536.0) as i64);
    for p in px.iter_mut().filter(|p| **p != 0) {
        let a = (*p >> 24) as i64;
        let c = [(*p >> 16 & 255) as i64, (*p >> 8 & 255) as i64, (*p & 255) as i64];
        let v = |i: usize| ((k[i][0] * c[0] + k[i][1] * c[1] + k[i][2] * c[2] + o[i] * a + 32768) >> 16).clamp(0, a) as u32;
        *p = (a as u32) << 24 | v(0) << 16 | v(1) << 8 | v(2);
    }
}
