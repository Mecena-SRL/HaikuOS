//! Disegno della display list di una pagina nell'area del contenuto: gruppi (ritagli, box fissi,
//! riquadri che scorrono, livelli), testo. Le coordinate della pagina sono px CSS.

use crate::faces;
use crate::rnd;
use crate::sheet::{ceil, meet, Corner, Cut, Grad, Ink, Round, Shape, Sheet, Side, Soft, Tiled};
use crate::surface::RgbSurface;
use alloc::collections::{btree_map::Entry, BTreeMap};
use alloc::rc::{Rc, Weak};
use alloc::vec::Vec;
use haiku_gui::layout::Rect;
use web::css::values::Color;
use web::font::{Face, Glyph};
use web::image::{ImageCache, Photo, Pic};
use web::layout::{part, BulletKind, Item, LayerSpec, Page, Paint, Radii, Scroller, View};
use web::math::sqrt;
use web::mem::{Free, Meter};
use web::raster::{blend, lerp, over, premul, scale, Mask, Raster, Sampler};
use web::svg::{cover, fx, Svg};

/// Byte delle cose tenute da parte fra un disegno e l'altro.
const MAX_GLYPHS: usize = 4 << 20;
const MAX_SOFTS: usize = 4 << 20;
const MAX_IMAGES: usize = 32 << 20;
/// Pixel di una copia sola: un'immagine ingrandita di più si legge dall'originale.
const MAX_SCALED: i64 = 4 << 20;
/// Pixel per em oltre i quali un segno si disegna solo dove si vede, e non si tiene.
const BIG: f32 = 256.0;

/// Disegna le pagine e tiene pronti glifi, angoli, ombre e immagini già ridimensionate.
#[derive(Default)]
pub struct Painter {
    glyphs: BTreeMap<(u32, u16, u32), Mask>,
    glyph_bytes: usize,
    /// Appoggio per i segni di un testo.
    line: Vec<Glyph>,
    corners: Vec<((u32, u32), Rc<Corner>)>,
    softs: Vec<([u32; 11], Rc<Soft>)>,
    images: Vec<Ready>,
    /// Disegni SVG già in pixel: misura del disegno intero, parte disegnata.
    vectors: Vec<(Rc<Svg>, (i32, i32), Rect, Rc<Vec<u32>>)>,
    /// Dove si vede un video, un'animazione o un'immagine che aspetta, e se all'ultimo giro c'era ancora.
    films: Vec<(Rect, bool)>,
    /// Lavoro per le immagini nuove in un giro, in milioni di pixel (0 = tutte subito): le altre aspettano il prossimo.
    step: u32,
    /// Quello di questo giro, e se qualcuna aspetta.
    done: usize,
    more: bool,
    /// Pixel che le foto di questo giro possono ancora tenere.
    room: usize,
}

/// Una foto premoltiplicata per un riquadro grande `ask`, a `w`×`h` pixel (nessuno se il file è rovinato o se non ci stava).
#[derive(Clone)]
struct Ready {
    photo: Weak<Photo>,
    frame: u32,
    ask: (i32, i32),
    px: Rc<Vec<u32>>,
    w: i32,
    h: i32,
    /// Quanta memoria c'era se non è bastata: si riprova quando è il doppio.
    short: usize,
}

/// Butta le cose più vecchie finché tutte insieme stanno in `most` byte, e in metà della memoria che c'è: torna quanti sono.
fn trim<T>(v: &mut Vec<T>, most: usize, free: Free, bytes: impl Fn(&T) -> usize) -> usize {
    // Anche le piccole contano: sono da cercare una per una.
    let size = |t: &T| bytes(t) + 4096;
    let mut all: usize = v.iter().map(size).sum();
    let most = most.min(all.saturating_add(free.share(1)) / 2);
    let old = v.iter().take(v.len().saturating_sub(1)).take_while(|t| all > most && (all -= size(t)) == ()).count();
    v.drain(..old);
    most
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
    m: &'p Meter,
}

fn empty(r: Rect) -> bool {
    r.w <= 0 || r.h <= 0
}

fn grow(r: Rect, by: i32) -> Rect {
    Rect::new(r.x - by, r.y - by, r.w + 2 * by, r.h + 2 * by)
}

impl Painter {
    /// Un pittore che prepara le immagini nuove poche per volta, circa `step` milioni di pixel a giro: finché ce n'è ancora
    /// (`more`) chi lo usa chiama `films`.
    pub fn paced(step: u32) -> Painter {
        Painter { step, ..Painter::default() }
    }

    /// Disegna `page` in `area` (px dello schermo) vista da `view`, con `zoom` px dello schermo per px CSS.
    pub fn page(&mut self, s: &mut RgbSurface, page: &Page, images: Option<&ImageCache>, area: Rect, view: &View, zoom: f32) {
        self.films.clear();
        if let Some(i) = images {
            i.unsee();
        }
        self.parts(s, page, images, area, view, zoom, &[meet(area, Rect::new(0, 0, s.w, s.h))]);
    }

    /// Come `page`, quando dall'ultima volta sono andati avanti solo video e animazioni: ridipinge solo loro, e le
    /// immagini che aspettavano.
    pub fn films(&mut self, s: &mut RgbSurface, page: &Page, images: Option<&ImageCache>, area: Rect, view: &View, zoom: f32) {
        let all: Vec<Rect> = self.films.iter_mut().map(|f| (f.0, f.1 = false).0).collect();
        self.parts(s, page, images, area, view, zoom, &all);
        self.films.retain(|f| f.1);
    }

    /// C'è ancora qualche immagine che aspetta?
    pub fn more(&self) -> bool {
        self.more
    }

    /// `r` si ridipinge al prossimo giro: con il riquadro più piccolo che lo contiene, o da solo.
    fn film(&mut self, r: Rect) {
        if self.films.len() >= 64 {
            // Tanti pezzetti costano più di uno grande che li tiene tutti.
            let all = self.films.drain(..).fold(r, |a, (b, _)| {
                let (x, y) = (a.x.min(b.x), a.y.min(b.y));
                Rect::new(x, y, (a.x + a.w).max(b.x + b.w) - x, (a.y + a.h).max(b.y + b.h) - y)
            });
            self.films.push((all, true));
        }
        match self.films.iter_mut().filter(|f| meet(f.0, r) == r).min_by_key(|f| f.0.w as i64 * f.0.h as i64) {
            Some(f) => f.1 = true,
            None => self.films.push((r, true)),
        }
    }

    /// Tocca a un'altra immagine nuova, che si vede in `r`? Se no aspetta il prossimo giro.
    fn turn(&mut self, r: Rect) -> bool {
        let wait = self.step > 0 && self.done >= (self.step as usize) << 20;
        if wait {
            self.more = true;
            self.film(r);
        }
        !wait
    }

    /// I pezzi `all` della pagina.
    #[allow(clippy::too_many_arguments)]
    fn parts(&mut self, s: &mut RgbSurface, page: &Page, images: Option<&ImageCache>, area: Rect, view: &View, zoom: f32, all: &[Rect]) {
        let free = images.map_or(Free::default(), |i| i.free);
        let m = Meter::new(free, all.iter().map(|r| r.w as usize * r.h as usize).sum());
        (self.done, self.more) = (0, false);
        self.room = trim(&mut self.images, MAX_IMAGES, free, |i| i.px.len() * 4) / 4;
        trim(&mut self.vectors, MAX_IMAGES, free, |i| i.3.len() * 4);
        for r in all {
            let cut = Cut { r: *r, round: None };
            let mut sheet = Sheet { px: s.buf, stride: s.w, r: Rect::new(0, 0, s.w, s.h), m: &m };
            sheet.rect(&cut, *r, over(0xffff_ffff, premul(page.background)));
            let map = Map { z: zoom, x: area.x as f32, y: area.y as f32 }.shift(0, -rnd(view.scroll * zoom));
            Run { p: self, page, images, view, m: &m }.group(&mut sheet, 0, St { map, cut });
        }
    }

    fn corner(&mut self, rx: f32, ry: f32, m: &Meter) -> Option<Rc<Corner>> {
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
        let (rx, ry) = (rx.min(8192.0), ry.min(8192.0));
        if !m.spend((rx + ry) as usize * 40) {
            return None;
        }
        let c = Rc::new(Corner::new(rx, ry));
        self.corners.push((key, c.clone()));
        Some(c)
    }

    fn rounded(&mut self, r: Rect, radii: [(f32, f32); 4], m: &Meter) -> Shape {
        Shape { r, c: radii.map(|(x, y)| self.corner(x, y, m)) }
    }

    /// Disegno `svg` nel riquadro `r` del dispositivo; se è enorme, solo la parte che sta in `cut`. `None` se non si vede,
    /// se aspetta o se non c'è memoria.
    fn vector(&mut self, svg: &Rc<Svg>, r: Rect, repeat: (bool, bool), cut: Rect, m: &Meter) -> Option<Tiled> {
        let size = (r.w as f32, r.h as f32);
        let free = m.limit.free;
        let mut area = Rect::new(0, 0, r.w, r.h);
        if svg.open {
            let b = svg.extent(size);
            let (x, y) = (-ceil(-b[0]), -ceil(-b[1]));
            area = Rect::new(x, y, ceil(b[2]) - x, ceil(b[3]) - y);
        }
        // Una mattonella che si ripete serve intera.
        let big = area.w as i64 * area.h as i64 > MAX_SCALED;
        let repeat = if big { (false, false) } else { repeat };
        if big {
            area = meet(area, Rect::new(cut.x - r.x, cut.y - r.y, cut.w, cut.h));
        }
        let tile = Rect::new(r.x + area.x, r.y + area.y, area.w, area.h);
        let seen = if repeat == (false, false) { meet(tile, cut) } else { cut };
        if empty(seen) {
            return None;
        }
        // Lo stesso disegno a ogni impaginazione è un altro oggetto: vale il contenuto.
        let equal = |v: &Rc<Svg>| Rc::ptr_eq(v, svg) || v.cost == svg.cost && m.spend(svg.cost / 16) && *v == *svg;
        let same = |v: &(Rc<Svg>, (i32, i32), Rect, Rc<Vec<u32>>)| v.1 == (r.w, r.h) && v.2 == area && equal(&v.0);
        let px = match self.vectors.iter().position(same) {
            Some(i) => {
                let mut e = self.vectors.remove(i);
                e.0 = svg.clone();
                self.vectors.push(e.clone());
                e.3
            }
            None => {
                if !self.turn(seen) {
                    return None;
                }
                let m = Meter::new(free, area.w as usize * area.h as usize);
                let had = m.left();
                let px = Rc::new(svg.paint(size, (area.x, area.y), area.w, area.h, &m)?);
                self.done += (had - m.left()) as usize / 4;
                self.vectors.push((svg.clone(), (r.w, r.h), area, px.clone()));
                trim(&mut self.vectors, MAX_IMAGES, free, |i| i.3.len() * 4);
                px
            }
        };
        Some(Tiled { px, w: area.w, h: area.h, tile, repeat })
    }

    /// La foto `img`, che si vede in `seen`, per un riquadro grande `ask`. `None` se il file è rovinato, se aspetta o se non
    /// c'è memoria.
    fn scaled(&mut self, img: &Rc<Photo>, ask: (i32, i32), seen: Rect, m: &Meter) -> Option<Ready> {
        let free = m.limit.free;
        let (frame, own) = (img.frame.get(), |i: &Ready| i.photo.as_ptr() == Rc::as_ptr(img));
        if let Some(i) = self.images.iter().position(|i| i.ask == ask && i.frame == frame && own(i)) {
            // In fondo l'ultima usata: le più vecchie si buttano per prime.
            let e = self.images.remove(i);
            if free.share(2) < e.short {
                self.room = self.room.saturating_sub(e.px.len());
                self.images.push(e.clone());
                return Some(e).filter(|e| !e.px.is_empty());
            }
        }
        m.spend(self.images.len() * 8);
        self.images.retain(|i| i.photo.strong_count() > 0 && (i.frame == frame || !own(i)));
        if !self.turn(seen) {
            return None;
        }
        let area = |s: (i32, i32)| s.0 as i64 * s.1 as i64;
        let nat = (img.width as i32, img.height as i32);
        let (mut w, mut h) = if area(ask) > MAX_SCALED && area(nat) < area(ask) { nat } else { ask };
        // al più metà del posto che resta: le foto di un giro ci stanno sempre tutte insieme, e il prossimo le ritrova
        let most = (self.room / 2).min(free.share(2) / 4) as i64;
        if area((w, h)) > most {
            let k = sqrt(most as f32 / area((w, h)) as f32);
            h = ((h as f32 * k) as i32).clamp(1, most.max(1) as i32);
            w = ((w as f32 * k) as i32).clamp(1, (most as i32 / h).max(1));
        }
        self.done += (area(nat) + area((w, h))) as usize;
        let px = img.at(w as u32, h as u32, free);
        self.room = self.room.saturating_sub(px.as_ref().map_or(0, Vec::len));
        let short = if px.is_some() { usize::MAX } else { free.share(1).max(1 << 20) };
        let e = Ready { photo: Rc::downgrade(img), frame, ask, px: Rc::new(px.unwrap_or_default()), w, h, short };
        self.images.push(e.clone());
        trim(&mut self.images, MAX_IMAGES, free, |i| i.px.len() * 4);
        Some(e).filter(|e| !e.px.is_empty())
    }
}

impl<'p> Run<'p> {
    /// Disegna da `k` alla chiusura del gruppo; restituisce il primo comando dopo.
    fn group(&mut self, sh: &mut Sheet, mut k: usize, st: St) -> usize {
        let page = self.page;
        if self.m.limit.deep() {
            return self.skip(k);
        }
        while let Some(it) = page.items.get(k) {
            if !self.m.spend(8) {
                return page.items.len();
            }
            k += 1;
            match it {
                Item::Clip { rect: None } | Item::Layer { spec: None } | Item::Pin { pin: None } | Item::Scroll { id: None } => return k,
                Item::Clip { rect: Some((b, radius)) } => {
                    let r = meet(st.cut.r, st.map.rect(b));
                    if empty(r) {
                        k = self.skip(k);
                        continue;
                    }
                    let round = Round { shape: self.shape(&st.map, b, radius), up: st.cut.round };
                    let round = if round.shape.square() { st.cut.round } else { Some(&round) };
                    k = self.group(sh, k, St { map: st.map, cut: Cut { r, round } });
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
                    // Le barre si vedono dopo che si è cominciato a scorrere: prima coprirebbero il contenuto.
                    if s.bars && (x, y) != (0.0, 0.0) {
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
        let z = st.map.z;
        let o = ((l.origin.0 + l.shift.0) * z + st.map.x, (l.origin.1 + l.shift.1) * z + st.map.y);
        let op = (l.opacity.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
        if op == 0 || (l.m[0] * l.m[3] - l.m[1] * l.m[2]).abs() < 1e-5 {
            return self.skip(k);
        }
        // Scala del disegno: la più grande dei due assi, così la rotazione non sgrana.
        let by = sqrt(l.m[0] * l.m[0] + l.m[1] * l.m[1]).max(sqrt(l.m[2] * l.m[2] + l.m[3] * l.m[3])).min(4.0);
        // Una sfocatura larga si fa in piccolo e si ingrandisce: il dettaglio non c'è più.
        let filter = l.filter.as_ref();
        let by = by * filter.map_or(1.0, |f| (6.0 / (f.blur * z * by).max(6.0)).max(0.05));
        let far = fx::both(filter.map_or([0.0; 4], fx::spread), l.fx.as_ref().map_or([0.0; 4], |f| f.spread()));
        let plan = |by: f32| {
            let m = l.m.map(|v| v / by);
            let map = Map { z: z * by, x: o.0 - l.origin.0 * z * by, y: o.1 - l.origin.1 * z * by };
            let straight = m.iter().zip([1.0, 0.0, 0.0, 1.0]).all(|(a, b)| (a - b).abs() < 1e-3);
            let det = m[0] * m[3] - m[1] * m[2];
            let inv = [m[3] / det, -m[1] / det, -m[2] / det, m[0] / det];
            // Quello che c'è con quanto si spande, e quello che se ne vede con ciò che da fuori ci si spande dentro.
            let [le, to, ri, bo] = far.map(|v| ceil((v * map.z).min(1e6)));
            let (b, v) = (map.rect(&l.bounds), if straight { st.cut.r } else { bbox(st.cut.r, inv, o) });
            let r = meet(Rect::new(b.x - le - 1, b.y - to - 1, b.w + le + ri + 2, b.h + to + bo + 2), Rect::new(v.x - ri, v.y - bo, v.w + le + ri, v.h + to + bo));
            (m, map, straight, inv, r)
        };
        let mut p = plan(by);
        if p.2 && filter.is_none() && op == 255 && l.mask.is_empty() && l.clip.is_none() && l.fx.is_none() && l.blend == 0 && !l.apart {
            return self.group(sh, k, St { map: p.1, cut: st.cut });
        }
        // Un foglio troppo grande si fa più piccolo, e si ingrandisce posandolo.
        let (area, most) = (p.4.w as f32 * p.4.h as f32, (8 << 20).min(self.m.limit.left() / 8) as f32);
        if area > most {
            p = plan(by * sqrt(most / area) * 0.98);
        }
        let (m, map, straight, inv, r) = p;
        if empty(r) {
            return self.skip(k);
        }
        let Some(mut px) = self.m.sheet(r.w, r.h) else {
            return if straight { self.group(sh, k, St { map, cut: st.cut }) } else { self.skip(k) };
        };
        let films = core::mem::take(&mut self.p.films);
        let k = self.group(&mut Sheet { px: &mut px, stride: r.w, r, m: self.m }, k, St { map, cut: Cut { r, round: None } });
        if !core::mem::replace(&mut self.p.films, films).is_empty() {
            // Girato o sfocato, il fotogramma si rifà con tutto il livello.
            self.p.film(meet(if straight { r } else { bbox(r, m, o) }, st.cut.r));
        }
        // Dalla pagina a questo foglio.
        let to = [map.z, 0.0, 0.0, map.z, map.x - r.x as f32, map.y - r.y as f32];
        if let Some(f) = &l.fx {
            f.run(&mut px, r.w as usize, &to, self.m);
        }
        if let Some(f) = filter.filter(|_| self.m.spend(px.len() * 40)) {
            fx::css(f, &mut px, r.w as usize, map.z);
        }
        if let Some(c) = l.clip.as_ref().and_then(|c| cover(c, &to, r.w, r.h, self.m)) {
            px.iter_mut().zip(c).for_each(|(p, a)| *p = scale(*p, a as u32));
        }
        if !l.mask.is_empty() {
            self.mask(&mut px, r, &map, &l.mask);
        }
        if straight && l.blend > 0 {
            // La fusione guarda ciò che sta già sul foglio.
            let c = meet(r, st.cut.r);
            if !sh.dear(c, 16) {
                return k;
            }
            for y in c.y..c.y + c.h {
                for x in c.x..c.x + c.w {
                    let i = ((y - sh.r.y) * sh.stride + x - sh.r.x) as usize;
                    let p = scale(px[((y - r.y) * r.w + x - r.x) as usize], op * st.cut.at(x, y) / 255);
                    sh.px[i] = blend(l.blend, sh.px[i], p);
                }
            }
        } else if straight {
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
        let Some(mut one) = self.m.sheet(r.w, r.h).filter(|_| self.m.limit.room(px.len())) else { return };
        let mut all = alloc::vec![0u8; px.len()];
        for (i, (rect, paint, op)) in layers.iter().enumerate().rev() {
            if !self.m.spend(px.len() * 4) {
                break;
            }
            one.fill(0);
            let q = map.rect(rect);
            if let Some(ink) = self.ink(paint, map, q, r) {
                Sheet { px: &mut one, stride: r.w, r, m: self.m }.fill(&Cut { r, round: None }, &Shape::plain(q), &ink);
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
        self.p.rounded(b, radius.map(|v| (v.0 * map.z, v.1 * map.z)), self.m)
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
                if let Some(ink) = self.ink(paint, map, r, cut.r) {
                    sh.fill(cut, &s, &ink);
                }
            }
            Item::Image { rect, at, radius, src, near, .. } => {
                if empty(meet(map.rect(rect), cut.r)) {
                    return;
                }
                let s = self.shape(map, rect, radius);
                if let Some(ink) = src.as_deref().and_then(|u| self.tiled(u, map.rect(at), cut.r, (false, false), *near)) {
                    sh.fill(cut, &s, &ink);
                }
            }
            Item::Vector { rect, radius, svg, .. } => {
                let r = map.rect(rect);
                if empty(r) || (!svg.open && empty(meet(r, cut.r))) {
                    return;
                }
                if let Some(t) = self.p.vector(svg, r, (false, false), cut.r, self.m) {
                    let s = if svg.open { Shape::plain(t.tile) } else { self.shape(map, rect, radius) };
                    sh.fill(cut, &s, &Ink::Image(t));
                }
            }
            Item::Border { rect, radius, width, color, dash } => {
                let r = map.rect(rect);
                if empty(meet(r, cut.r)) || width.iter().zip(color).all(|(w, c)| *w <= 0.0 || c.a == 0) {
                    return;
                }
                let w = width.map(|w| if w > 0.0 { ((w * map.z + 0.01).min(1e6) as i32).max(1) } else { 0 });
                let out = self.shape(map, rect, radius);
                let inn = Rect::new(r.x + w[3], r.y + w[0], (r.w - w[1] - w[3]).max(0), (r.h - w[0] - w[2]).max(0));
                let c = |i: usize, side: usize, top: usize| (radius[i].0 * map.z - w[side] as f32, radius[i].1 * map.z - w[top] as f32);
                let inn = self.p.rounded(inn, [c(0, 3, 0), c(1, 1, 0), c(2, 1, 2), c(3, 3, 2)], self.m);
                sh.border(cut, &out, &inn, core::array::from_fn(|i| Side { c: premul(color[i]), dash: dash[i] }));
            }
            Item::Shadow { rect, radius, blur, color, inset, cut: (hole, hole_radius) } => {
                let r = map.rect(rect);
                let b = (blur * map.z).min(1e5);
                let pad = ceil(b * 1.5);
                if empty(meet(if *inset { map.rect(hole) } else { grow(r, pad) }, cut.r)) || color.a == 0 {
                    return;
                }
                let s = self.shape(map, rect, radius);
                let hole = self.shape(map, hole, hole_radius);
                let c = premul(*color);
                // Sotto il pixel e mezzo la sfocatura non si fa.
                if b < 1.6 {
                    return sh.shadow(cut, None, &s, c, *inset, &hole);
                }
                // Una larga si fa in piccolo: sfuma così piano che non si vede.
                let far = radius.iter().fold(0.0f32, |m, v| m.max(v.0).max(v.1)) * map.z;
                let k = (0..16).find(|k| b.max((6.0 * b + 2.0 * far) / 16.0) / (1 << k) as f32 <= 64.0).unwrap_or(16);
                let t = 1.0 / (1 << k) as f32;
                // Basta sfocare gli angoli: lati e centro si ripetono.
                let core = 2 * (ceil(b * t * 1.5) + ceil(far * t)) + 2;
                let side = |v: i32| ceil(v as f32 * t).clamp(0, core);
                let small = Rect::new(0, 0, side(r.w), side(r.h));
                let q = |v: f32| (v * 8.0) as u32;
                let mut key = [0; 11];
                key[..3].copy_from_slice(&[small.w as u32, small.h as u32, q(b)]);
                key[3..].iter_mut().zip(radius.iter().flat_map(|v| [v.0, v.1])).for_each(|(k, v)| *k = q(v * map.z));
                let m = match self.p.softs.iter().find(|s| s.0 == key) {
                    Some(m) => m.1.clone(),
                    None => {
                        let s = if k == 0 { Shape { r: small, c: s.c.clone() } } else { self.p.rounded(small, radius.map(|v| (v.0 * map.z * t, v.1 * map.z * t)), self.m) };
                        let Some(m) = Soft::new(&s, b * t, k, self.m).map(Rc::new) else { return };
                        self.p.softs.push((key, m.clone()));
                        trim(&mut self.p.softs, MAX_SOFTS, self.m.limit.free, |s| s.1.a.len());
                        m
                    }
                };
                sh.shadow(cut, Some(&m), &s, c, *inset, &hole);
            }
            Item::Text { .. } => self.text(sh, st, it),
            Item::Caret { rect, color } if !self.view.off => {
                let r = map.rect(rect);
                sh.rect(cut, Rect::new(r.x, r.y, r.w.max(1), r.h), premul(*color));
            }
            Item::Bullet { x, y, size, kind, color } => {
                // un cerchio vuoto ha il tratto a cavallo del bordo
                let ring = if *kind == BulletKind::Circle { 0.5 } else { 0.0 };
                let r = map.rect(&web::layout::Rect::new(*x - ring, *y - ring, *size + 2.0 * ring, *size + 2.0 * ring));
                let (d, ink) = (r.w.max(1), Ink::Flat(premul(*color)));
                let r = Rect::new(r.x, r.y, d, d);
                let n = d as usize * d as usize;
                if empty(meet(r, cut.r)) || d > 2048 || !self.m.limit.room(n * 5) || !self.m.spend(n) {
                    return;
                }
                let round = [(d as f32 / 2.0, d as f32 / 2.0); 4];
                match kind {
                    BulletKind::Square => sh.fill(cut, &Shape::plain(r), &ink),
                    BulletKind::Disc => sh.fill(cut, &self.p.rounded(r, round, self.m), &ink),
                    BulletKind::Circle => {
                        let w = ((d as f32 / (size + 1.0) + 0.5) as i32).max(1);
                        let out = self.p.rounded(r, round, self.m);
                        let inn = self.p.rounded(grow(r, -w), round.map(|v| (v.0 - w as f32, v.1 - w as f32)), self.m);
                        sh.border(cut, &out, &inn, [Side { c: premul(*color), dash: 0 }; 4]);
                    }
                    BulletKind::Right | BulletKind::Down | BulletKind::Arrow => {
                        let f = d as f32;
                        let p = match kind {
                            BulletKind::Right => [(0.0, 0.0), (0.86, 0.5), (0.0, 1.0)],
                            BulletKind::Down => [(0.0, 0.07), (1.0, 0.07), (0.5, 0.93)],
                            _ => [(0.0, 0.2), (1.0, 0.2), (0.5, 0.85)],
                        };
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

    /// Che cosa riempie: colore, sfumatura o immagine. `r` è il riquadro nel dispositivo, `seen` la
    /// parte che si vede.
    fn ink(&mut self, paint: &Paint, map: &Map, r: Rect, seen: Rect) -> Option<Ink> {
        Some(match paint {
            Paint::Color(c) => Ink::Flat(premul(*c)),
            Paint::Gradient(g, tile) => Ink::Grad(Grad::new(g, r, map.z, (map.x, map.y), tile.map(|(t, rep)| (tile_of(map, &t), rep)))?),
            Paint::Image { src, tile, repeat, near } => return self.tiled(src, tile_of(map, tile), seen, *repeat, *near),
        })
    }

    fn tiled(&mut self, src: &str, tile: Rect, seen: Rect, repeat: (bool, bool), near: bool) -> Option<Ink> {
        let pic = self.images?.find(src)?;
        let p = if repeat == (false, false) { meet(tile, seen) } else { seen };
        if empty(tile) || empty(p) {
            return None;
        }
        Some(Ink::Image(match pic {
            Pic::Photo(i) => {
                i.seen.set(true);
                if i.moves() {
                    self.p.film(p);
                }
                // a quadretti: l'immagine com'è, se da ingrandire
                let (nat, ask) = ((i.width as i32, i.height as i32), (tile.w, tile.h));
                let r = self.p.scaled(i, if near && nat.0 < ask.0 && nat.1 < ask.1 { nat } else { ask }, p, self.m)?;
                Tiled { px: r.px, w: r.w, h: r.h, tile, repeat }
            }
            Pic::Canvas(c) => {
                let (p, (w, h), px) = (meet(tile, seen), c.size(), c.px());
                if empty(p) || px.is_empty() {
                    return None;
                }
                self.p.film(p);
                if near || (w, h) == (tile.w, tile.h) {
                    return Some(Ink::Image(Tiled { px, w, h, tile, repeat: (false, false) }));
                }
                let n = p.w as usize * p.h as usize;
                if !self.m.limit.room(n * 4) || !self.m.spend(n * 8) {
                    return None;
                }
                let m = [tile.w as f32 / w as f32, 0.0, 0.0, tile.h as f32 / h as f32, (tile.x - p.x) as f32, (tile.y - p.y) as f32];
                let s = Sampler::part(&px, w as usize, (w, h), &m, [2, 2], false)?;
                let px = (0..p.h).flat_map(|y| (0..p.w).map(move |x| (x, y))).map(|(x, y)| s.at(x, y)).collect();
                Tiled { px: Rc::new(px), w: p.w, h: p.h, tile: p, repeat: (false, false) }
            }
            Pic::Vector(v) => self.p.vector(v, tile, repeat, seen, self.m)?,
            Pic::Film(f) => {
                let p = meet(tile, seen);
                let n = p.w as usize * p.h as usize;
                if n == 0 {
                    return None;
                }
                self.p.film(p);
                if !self.m.limit.room(n * 4) || !self.m.spend(n * 8) {
                    return None;
                }
                let px = f.part((tile.w as u32, tile.h as u32), [p.x - tile.x, p.y - tile.y, p.w, p.h].map(|v| v as u32)).px;
                Tiled { px: Rc::new(px), w: p.w, h: p.h, tile: p, repeat: (false, false) }
            }
        }))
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
            Some((r, p)) => self.ink(p, map, map.rect(r), cut.r).unwrap_or(Ink::Flat(0)),
            None => Ink::Flat(premul(*color)),
        };
        let (x0, x1) = (rnd(x * map.z + map.x), rnd((x + w) * map.z + map.x));
        let thick = (rnd(px / 16.0)).max(1);
        if *underline {
            sh.rect(cut, Rect::new(x0, by + rnd(px * 0.1).max(1), x1 - x0, thick), premul(*line));
        }
        if !matches!(ink, Ink::Flat(c) if c >> 24 == 0) {
            let mut line = core::mem::take(&mut self.p.line);
            let (mut pen, k, end, mut rest) = (x * map.z + map.x, px / 65536.0, (cut.r.x + cut.r.w + em) as f32, text.as_str());
            // Un testo lunghissimo si prepara a pezzi, finché si vede.
            while !rest.is_empty() && pen <= end && self.m.left() > 0 {
                let (now, then) = rest.split_at(part(rest));
                rest = then;
                line.clear();
                face.shape(now, gap.0 != 0.0, &mut line);
                for g in &line {
                    if pen > end || !self.m.spend(64) {
                        break;
                    }
                    // La penna si ferma ogni quarto di pixel: basta per spaziature regolari.
                    let q = rnd((pen + g.dx as f32 * k) * 4.0);
                    let y = by - rnd(g.dy as f32 * k);
                    let mut put = |p: &mut Painter, g: &Glyph, ink: &Ink| {
                        let big = (px > BIG).then(|| faces::mask(face, g, px, (q & 3) as f32 / 4.0, Rect::new(cut.r.x - (q >> 2), cut.r.y - y, cut.r.w, cut.r.h), self.m));
                        let m = match &big {
                            Some(m) => m.as_ref(),
                            None => p.glyph(face, g, px, (q & 3) as u32, self.m),
                        };
                        if let Some(m) = m {
                            sh.stamp(cut, m, (q >> 2) + m.ox, y + m.oy, ink);
                        }
                    };
                    match face.layers(g) {
                        // Un'emoji ha i suoi colori, strato per strato.
                        Some(l) => l.iter().take_while(|_| self.m.spend(64)).for_each(|(g, c)| match c {
                            Some(c) => put(&mut *self.p, g, &Ink::Flat(premul(*c))),
                            None => put(&mut *self.p, g, &ink),
                        }),
                        None if g.space => {}
                        None => put(&mut *self.p, g, &ink),
                    }
                    pen += g.adv as f32 * k + (if g.mark { 0.0 } else { gap.0 } + if g.space { gap.1 } else { 0.0 }) * map.z;
                }
            }
            self.p.line = line;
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
            let b = self.p.rounded(Rect::new(r.x + r.w - w - 2, r.y + y, w, len), round, self.m);
            sh.fill(&st.cut, &b, &ink);
        }
        if s.axes.0 && m.0 > 0.5 {
            let (x, len) = bar(r.w, s.content.0, m.0, at.0);
            let b = self.p.rounded(Rect::new(r.x + x, r.y + r.h - w - 2, len, w), round, self.m);
            sh.fill(&st.cut, &b, &ink);
        }
    }
}

impl Painter {
    /// Maschera di un segno, con la penna a `phase` quarti di pixel; `None` se non c'è memoria.
    fn glyph(&mut self, face: &Face, g: &Glyph, px: f32, phase: u32, k: &Meter) -> Option<&Mask> {
        if self.glyph_bytes > MAX_GLYPHS {
            self.glyphs.clear();
            self.glyph_bytes = 0;
        }
        let key = (face.cut(g).map_or(0, |c| c.id), g.gid, (px * 16.0) as u32 * 4 + phase);
        Some(match self.glyphs.entry(key) {
            Entry::Occupied(e) => e.into_mut(),
            Entry::Vacant(e) => {
                let m = faces::mask(face, g, px, phase as f32 / 4.0, Rect::new(-4096, -4096, 8192, 8192), k)?;
                self.glyph_bytes += m.a.len() + 64;
                e.insert(m)
            }
        })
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
    let [x0, y0, x1, y1] = [x0, y0, x1, y1].map(|v| v.clamp(-5e8, 5e8));
    Rect::new(x0 as i32 - 2, y0 as i32 - 2, (x1 - x0) as i32 + 5, (y1 - y0) as i32 + 5)
}

/// Posa il foglio `px` (riquadro `r`) trasformato da `m` attorno a `o`: ogni pixel d'arrivo torna
/// indietro con `inv` e legge i quattro vicini.
#[allow(clippy::too_many_arguments)]
fn turned(sh: &mut Sheet, cut: &Cut, px: &[u32], r: Rect, m: [f32; 4], inv: [f32; 4], o: (f32, f32), op: u32) {
    let d = meet(bbox(r, m, o), cut.r);
    if !sh.dear(d, 6) {
        return;
    }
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
