//! Vista isometrica (stile CRPG e strategia anni '90): rombi 2:1, tile in rilievo (muri, alberi,
//! montagne, case come prismi con tetto), ordinamento per profondità, personaggi. Disegno a
//! righe piene senza antialiasing: veloce e con il bordo netto dei giochi PC dell'epoca.
//! Coordinate: le celle in 1/256 (`FX`), lo schermo in pixel; `Iso::cell_at` fa il contrario.

use crate::art;
use crate::model::{Dir, Map, Project, ThingKind};
use crate::play::{Play, STEP};
use alloc::vec::Vec;
use haiku_engine::raster::{mix, sin, Surface};

/// Unità per cella nelle coordinate frazionarie.
pub const FX: i32 = 256;

/// Proiezione: origine (dove cade l'angolo 0,0 della mappa) e larghezza del rombo.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Iso {
    pub ox: i32,
    pub oy: i32,
    /// Larghezza del rombo (pari); l'altezza è la metà.
    pub tw: i32,
    /// Spaccato: i muri davanti a questa cella (e vicini) si abbassano per non coprire chi
    /// cammina dietro (vista RPG). `None` = muri interi.
    pub cut: Option<(i32, i32)>,
}

impl Iso {
    /// Proiezione con il punto (`fx`, `fy`) in 1/256 di cella al centro di (`cx`, `cy`).
    pub fn centered(tw: i32, cx: i32, cy: i32, fx: i32, fy: i32) -> Iso {
        let tw = (tw & !3).max(8);
        let i = Iso { ox: 0, oy: 0, tw, cut: None };
        let (x, y) = i.pt(fx, fy);
        Iso { ox: cx - x, oy: cy - y, tw, cut: None }
    }
    pub fn th(&self) -> i32 {
        self.tw / 2
    }
    /// Punto del terreno (coordinate in 1/256 di cella) sullo schermo.
    pub fn pt(&self, fx: i32, fy: i32) -> (i32, i32) {
        (self.ox + (fx - fy) * self.tw / (2 * FX), self.oy + (fx + fy) * self.tw / (4 * FX))
    }
    /// Centro della cella.
    pub fn center(&self, x: i32, y: i32) -> (i32, i32) {
        self.pt(x * FX + FX / 2, y * FX + FX / 2)
    }
    /// Punto dello schermo → coordinate frazionarie del terreno (1/256 di cella).
    pub fn unproject(&self, sx: i32, sy: i32) -> (i32, i32) {
        let a = (sx - self.ox) * 2 * FX / self.tw;
        let b = (sy - self.oy) * 4 * FX / self.tw;
        ((a + b) / 2, (b - a) / 2)
    }
    /// Cella sotto il punto dello schermo (può essere fuori mappa).
    pub fn cell_at(&self, sx: i32, sy: i32) -> (i32, i32) {
        let (fx, fy) = self.unproject(sx, sy);
        (fx.div_euclid(FX), fy.div_euclid(FX))
    }
}

// ---------------------------------------------------------------- primitive a righe

/// Poligono convesso pieno (fino a 8 vertici) senza antialiasing; `a` < 255 = trasparente.
pub fn poly<S: Surface + ?Sized>(s: &mut S, pts: &[(i32, i32)], rgb: u32, a: u8) {
    let n = pts.len().min(8);
    if n < 3 {
        return;
    }
    let (mut y0, mut y1) = (i32::MAX, i32::MIN);
    for p in &pts[..n] {
        y0 = y0.min(p.1);
        y1 = y1.max(p.1);
    }
    let (y0, y1) = (y0.max(0), y1.min(s.height()));
    for y in y0..y1 {
        let yc = y * 2 + 1; // centro della riga, in mezzi pixel
        let (mut lo, mut hi) = (i32::MAX, i32::MIN);
        for k in 0..n {
            let (p, q) = (pts[k], pts[(k + 1) % n]);
            let (py, qy) = (p.1 * 2, q.1 * 2);
            if (py <= yc) != (qy <= yc) {
                let x = p.0 + (yc - py) * (q.0 - p.0) / (qy - py);
                lo = lo.min(x);
                hi = hi.max(x);
            }
        }
        if lo < hi {
            span(s, lo, hi, y, rgb, a);
        }
    }
}

fn span<S: Surface + ?Sized>(s: &mut S, x0: i32, x1: i32, y: i32, rgb: u32, a: u8) {
    let (x0, x1) = (x0.max(0), x1.min(s.width()));
    if x1 <= x0 {
        return;
    }
    if a == 255 {
        s.fill_rect(x0, y, x1 - x0, 1, rgb);
    } else {
        for x in x0..x1 {
            s.blend(x, y, rgb, a);
        }
    }
}

/// Ellisse piena senza antialiasing.
pub fn ellipse<S: Surface + ?Sized>(s: &mut S, cx: i32, cy: i32, rx: i32, ry: i32, rgb: u32, a: u8) {
    if rx <= 0 || ry <= 0 {
        return;
    }
    for dy in -ry..=ry {
        let t = 1.0 - (dy * dy) as f32 / (ry * ry) as f32;
        let hw = (rx as f32 * haiku_engine::raster::sqrt(t.max(0.0)) + 0.5) as i32;
        span(s, cx - hw, cx + hw, cy + dy, rgb, a);
    }
}

/// Rombo della cella (o di un rettangolo di celle) alzato di `up` pixel.
pub fn diamond<S: Surface + ?Sized>(s: &mut S, iso: &Iso, x: i32, y: i32, w: i32, h: i32, up: i32, rgb: u32, a: u8) {
    let c = corners(iso, x * FX, y * FX, w * FX, h * FX, up);
    poly(s, &c, rgb, a);
}

/// Contorno del rombo (cursore, selezione).
pub fn outline<S: Surface + ?Sized>(s: &mut S, iso: &Iso, x: i32, y: i32, w: i32, h: i32, rgb: u32, t: i32) {
    let c = corners(iso, x * FX, y * FX, w * FX, h * FX, 0);
    for k in 0..4 {
        line(s, c[k], c[(k + 1) % 4], rgb, t);
    }
}

/// Segmento spesso `t` (quadratini): basta per contorni e aste.
pub fn line<S: Surface + ?Sized>(s: &mut S, a: (i32, i32), b: (i32, i32), rgb: u32, t: i32) {
    let n = (b.0 - a.0).abs().max((b.1 - a.1).abs()).max(1);
    for i in 0..=n {
        let x = a.0 + (b.0 - a.0) * i / n;
        let y = a.1 + (b.1 - a.1) * i / n;
        s.fill_rect(x - t / 2, y - t / 2, t.max(1), t.max(1), rgb);
    }
}

/// Angoli in alto, destra, basso, sinistra del rettangolo di terreno, alzati di `up`.
fn corners(iso: &Iso, x: i32, y: i32, w: i32, h: i32, up: i32) -> [(i32, i32); 4] {
    let f = |a: i32, b: i32| {
        let (sx, sy) = iso.pt(a, b);
        (sx, sy - up)
    };
    [f(x, y), f(x + w, y), f(x + w, y + h), f(x, y + h)]
}

/// Prisma sul rettangolo di terreno (1/256 di cella), alto `hgt` px: facce sinistra, destra, sopra.
pub fn prism<S: Surface + ?Sized>(s: &mut S, iso: &Iso, x: i32, y: i32, w: i32, h: i32, hgt: i32, c: u32, top: u32, a: u8) {
    let g = corners(iso, x, y, w, h, 0);
    let u = corners(iso, x, y, w, h, hgt);
    let (left, right) = (art::dk(c, 20), art::dk(c, 45));
    poly(s, &[g[3], g[2], u[2], u[3]], left, a);
    poly(s, &[g[2], g[1], u[1], u[2]], right, a);
    poly(s, &u, top, a);
    if a == 255 && hgt > 2 {
        // Spigolo davanti, più scuro.
        s.fill_rect(g[2].0, u[2].1, 1, hgt, art::dk(c, 60));
    }
}

/// Tetto a due falde sopra il prisma: colmo lungo il lato più lungo, alto `rise` px.
pub fn roof<S: Surface + ?Sized>(s: &mut S, iso: &Iso, x: i32, y: i32, w: i32, h: i32, base: i32, rise: i32, c: u32, wall: u32, a: u8) {
    let b = corners(iso, x, y, w, h, base);
    let r = |a: i32, bb: i32| {
        let (sx, sy) = iso.pt(a, bb);
        (sx, sy - base - rise)
    };
    let (gable, back, front) = (art::dk(wall, 40), art::lt(c, 12), art::dk(c, 18));
    if w >= h {
        let (r0, r1) = (r(x, y + h / 2), r(x + w, y + h / 2));
        poly(s, &[b[0], b[1], r1, r0], back, a);
        poly(s, &[b[0], r0, b[3]], gable, a);
        poly(s, &[b[3], r0, r1, b[2]], front, a);
        poly(s, &[b[2], r1, b[1]], art::dk(wall, 55), a);
    } else {
        let (r0, r1) = (r(x + w / 2, y), r(x + w / 2, y + h));
        poly(s, &[b[0], b[1], r0], gable, a);
        poly(s, &[b[0], r0, r1, b[3]], back, a);
        poly(s, &[b[1], b[2], r1, r0], front, a);
        poly(s, &[b[3], r1, b[2]], art::dk(wall, 30), a);
    }
}

/// Piramide (montagne, tetti a padiglione, tende).
pub fn pyramid<S: Surface + ?Sized>(s: &mut S, iso: &Iso, x: i32, y: i32, w: i32, h: i32, base: i32, rise: i32, c: u32, a: u8) {
    let b = corners(iso, x, y, w, h, base);
    let (cx, cy) = iso.pt(x + w / 2, y + h / 2);
    let ap = (cx, cy - base - rise);
    poly(s, &[b[0], b[1], ap], art::lt(c, 15), a);
    poly(s, &[b[3], b[0], ap], art::lt(c, 5), a);
    poly(s, &[b[3], b[2], ap], art::dk(c, 15), a);
    poly(s, &[b[2], b[1], ap], art::dk(c, 40), a);
}

// ---------------------------------------------------------------- tile

fn hash(x: i32, y: i32) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^ (h >> 12)
}

fn color_of(p: &Project, ch: u8) -> (&str, u32) {
    let (art, _, c) = p.tile_def(ch);
    let c = if c != 0 { c } else { crate::presets::tile_art(art).map(|t| t.color).unwrap_or(0x808080) };
    (art, c)
}

/// Colore del terreno sotto la tile (gli oggetti in rilievo stanno sull'erba o sul pavimento).
fn ground_of(art: &str, c: u32) -> u32 {
    match art {
        "albero" | "montagna" | "pozzo" | "fiori" => 0x5DAE4B,
        "muro" | "casa" | "tetto" => 0x8A8070,
        "tavolo" | "letto" | "scaffale" | "porta" => 0xA0703C,
        "cristallo" => 0x5A5560,
        _ => c,
    }
}

/// Colore medio della cella per la minimappa.
pub fn mini_color(p: &Project, ch: u8) -> u32 {
    let (art, c) = color_of(p, ch);
    if art == "albero" {
        art::dk(c, 10)
    } else {
        c
    }
}

/// Terreno piatto di tutte le celle visibili.
pub fn ground<S: Surface + ?Sized>(s: &mut S, p: &Project, m: &Map, iso: &Iso, frame: u32) {
    let (w, h, tw, th) = (s.width(), s.height(), iso.tw, iso.th());
    for y in 0..m.h as i32 {
        for x in 0..m.w as i32 {
            let (cx, cy) = iso.center(x, y);
            if cx < -tw || cx > w + tw || cy < -th || cy > h + th {
                continue;
            }
            let ch = m.tiles[y as usize * m.w as usize + x as usize];
            let (art, c) = color_of(p, ch);
            if art == "vuoto" {
                continue;
            }
            let hv = hash(x, y);
            let mut g = ground_of(art, c);
            // Variazione leggera per cella: il terreno non sembra una scacchiera.
            g = if hv & 1 == 0 { art::lt(g, (hv >> 1 & 7) as u32) } else { art::dk(g, (hv >> 1 & 7) as u32) };
            let liquid = matches!(art, "acqua" | "lava" | "palude");
            if liquid {
                let wave = sin(frame as f32 * 0.06 + (x * 3 + y * 2) as f32 * 0.7);
                g = if wave > 0.0 { art::lt(g, (wave * 18.0) as u32) } else { art::dk(g, (-wave * 14.0) as u32) };
            }
            diamond(s, iso, x, y, 1, 1, 0, g, 255);
            detail(s, art, c, hv, cx, cy, tw, frame, x, y);
        }
    }
}

/// Piccoli dettagli piatti: ciuffi d'erba, onde, assi, sassi.
fn detail<S: Surface + ?Sized>(s: &mut S, art: &str, c: u32, hv: u32, cx: i32, cy: i32, tw: i32, frame: u32, x: i32, y: i32) {
    let k = (tw / 32).max(1);
    let off = |i: u32| -> (i32, i32) {
        let a = (hash(hv as i32, i as i32) % 1000) as i32 - 500;
        let b = (hash(i as i32, hv as i32) % 1000) as i32 - 500;
        (cx + a * tw / 2600, cy + b * tw / 5200)
    };
    match art {
        "erba" | "albero" | "montagna" | "pozzo" => {
            for i in 0..3 {
                let (px, py) = off(i);
                s.fill_rect(px, py - 2 * k, k, 2 * k, art::dk(0x5DAE4B, 30));
            }
        }
        "fiori" => {
            const P: [u32; 4] = [0xFFFFFF, 0xFFD54A, 0xFF7AA8, 0xB08CFF];
            for i in 0..4 {
                let (px, py) = off(i);
                s.fill_rect(px, py, 2 * k, 2 * k, P[(hv >> i) as usize % 4]);
            }
        }
        "acqua" => {
            let t = (frame / 20 + (x + y) as u32) % 4;
            let (px, py) = off(t);
            s.fill_rect(px - 3 * k, py, 6 * k, k, art::lt(c, 45));
        }
        "sentiero" | "sabbia" | "grotta" | "neve" => {
            for i in 0..2 {
                let (px, py) = off(i + 7);
                s.fill_rect(px, py, 2 * k, k, art::dk(c, 22));
            }
        }
        "legno" | "pavimento" | "ponte" => {
            let (l, r) = ((cx - tw / 4, cy), (cx + tw / 4, cy));
            line(s, (l.0, l.1), (cx, cy - tw / 8), art::dk(c, 25), 1);
            line(s, (cx, cy + tw / 8), (r.0, r.1), art::dk(c, 25), 1);
        }
        "lava" => {
            let (px, py) = off(frame / 15 % 5);
            s.fill_rect(px, py, 3 * k, 2 * k, 0xFFE07A);
        }
        _ => {}
    }
}

/// Altezza (px) della tile in rilievo, 0 = piatta.
fn tall(art: &str, th: i32) -> i32 {
    match art {
        "muro" | "casa" => th * 3 / 2,
        "tetto" => th * 3 / 2,
        "albero" => th * 2,
        "montagna" => th * 2,
        "scaffale" => th,
        "tavolo" | "letto" | "pozzo" => th / 2,
        "cristallo" => th,
        _ => 0,
    }
}

/// Disegna la tile in rilievo della cella (`x`, `y`) se c'è.
pub fn raised<S: Surface + ?Sized>(s: &mut S, p: &Project, m: &Map, iso: &Iso, x: i32, y: i32, frame: u32) {
    let Some(ch) = m.tile(x, y) else { return };
    let (art, c) = color_of(p, ch);
    let th = iso.th();
    let hv = hash(x, y);
    let (gx, gy) = (x * FX, y * FX);
    let (cx, cy) = iso.center(x, y);
    // Spaccato: muro basso davanti a chi cammina.
    if let Some((px, py)) = iso.cut {
        let front = x + y > px + py && (x - px).abs() <= 3 && (y - py).abs() <= 3 && x >= px - 1 && y >= py - 1;
        if front && matches!(art, "muro" | "casa" | "tetto" | "scaffale") {
            let c = if art == "tetto" { 0xD9C4A0 } else { c };
            prism(s, iso, gx, gy, FX, FX, th / 3, c, art::lt(c, 15), 255);
            return;
        }
    }
    match art {
        "muro" => prism(s, iso, gx, gy, FX, FX, tall(art, th), c, art::lt(c, 15), 255),
        "casa" => {
            let hgt = tall(art, th);
            prism(s, iso, gx, gy, FX, FX, hgt, c, art::lt(c, 10), 255);
            // Finestra sulla faccia sinistra.
            let (lx, ly) = iso.pt(gx + FX / 2, gy + FX);
            poly(s, &[(lx - th / 2, ly - hgt / 2 - th / 4), (lx - th / 6, ly - hgt / 2 - th / 12), (lx - th / 6, ly - hgt / 4), (lx - th / 2, ly - hgt / 4 - th / 6)], 0x3A3050, 255);
        }
        "tetto" => {
            // Sotto il tetto il muro è alto come le facciate; il tetto sporge sopra.
            let hgt = tall("casa", th);
            prism(s, iso, gx, gy, FX, FX, hgt, 0xD9C4A0, c, 255);
            pyramid(s, iso, gx - FX / 16, gy - FX / 16, FX + FX / 8, FX + FX / 8, hgt, th, c, 255);
        }
        "albero" => tree(s, cx, cy, th, c, hv),
        "montagna" => {
            let rise = th * 2 + (hv % 3) as i32 * th / 3;
            pyramid(s, iso, gx, gy, FX, FX, 0, rise, c, 255);
            let ap = (cx, cy - rise);
            poly(s, &[ap, (cx - th / 3, cy - rise * 2 / 3), (cx, cy - rise * 3 / 5), (cx + th / 3, cy - rise * 2 / 3)], 0xF4F6FA, 255);
        }
        "scaffale" => prism(s, iso, gx + FX / 8, gy + FX / 8, FX * 3 / 4, FX * 3 / 4, tall(art, th), c, art::lt(c, 10), 255),
        "tavolo" | "letto" => {
            prism(s, iso, gx + FX / 6, gy + FX / 6, FX * 2 / 3, FX * 2 / 3, tall(art, th), c, art::lt(c, 25), 255);
            if art == "letto" {
                diamond_f(s, iso, gx + FX / 6, gy + FX / 6, FX * 2 / 3, FX / 4, tall(art, th), 0xFFFFFF);
            }
        }
        "pozzo" => {
            ellipse(s, cx, cy, th * 2 / 3, th / 3, art::dk(c, 30), 255);
            ellipse(s, cx, cy - th / 4, th * 2 / 3, th / 3, c, 255);
            ellipse(s, cx, cy - th / 4, th / 2, th / 4, 0x1E3A6A, 255);
        }
        "cristallo" => {
            let t = sin(frame as f32 * 0.08 + x as f32) * 0.5 + 0.5;
            let g = art::lt(c, (t * 40.0) as u32);
            poly(s, &[(cx, cy - th * 3 / 2), (cx + th / 4, cy - th / 2), (cx, cy), (cx - th / 4, cy - th / 2)], g, 255);
            poly(s, &[(cx + th / 3, cy - th), (cx + th / 2, cy - th / 3), (cx + th / 4, cy)], art::dk(c, 20), 255);
        }
        _ => {}
    }
}

fn diamond_f<S: Surface + ?Sized>(s: &mut S, iso: &Iso, x: i32, y: i32, w: i32, h: i32, up: i32, rgb: u32) {
    let c = corners(iso, x, y, w, h, up);
    poly(s, &c, rgb, 255);
}

/// Albero: tronco e chioma tonda, o abete (dal seme `hv`).
pub fn tree<S: Surface + ?Sized>(s: &mut S, cx: i32, cy: i32, th: i32, c: u32, hv: u32) {
    let k = th as f32 / 16.0;
    let kk = |v: f32| (v * k) as i32;
    ellipse(s, cx, cy, kk(9.0), kk(4.0), 0x000000, 60);
    s.fill_rect(cx - kk(1.5), cy - kk(12.0), kk(3.0).max(1), kk(12.0), 0x6B4423);
    if hv % 3 == 0 {
        // Abete: tre triangoli.
        let c = art::dk(c, 10);
        for i in 0..3 {
            let base = cy - kk(8.0) - i * kk(8.0);
            let hw = kk(10.0) - i * kk(2.5);
            poly(s, &[(cx - hw, base), (cx, base - kk(13.0)), (cx + hw, base)], if i % 2 == 0 { c } else { art::lt(c, 8) }, 255);
            poly(s, &[(cx, base), (cx, base - kk(13.0)), (cx + hw, base)], art::dk(c, 20), 255);
        }
    } else {
        let r = kk(9.0) + (hv % 5) as i32 * th / 40;
        ellipse(s, cx, cy - kk(20.0), r, r * 9 / 10, art::dk(c, 15), 255);
        ellipse(s, cx - r / 4, cy - kk(22.0), r * 3 / 4, r * 2 / 3, c, 255);
        ellipse(s, cx - r / 3, cy - kk(25.0), r / 3, r / 4, art::lt(c, 25), 255);
    }
}

// ---------------------------------------------------------------- scena

/// Oggetto da ordinare per profondità: chiave (fx + fy del punto davanti) e segno.
/// Segno con il bit alto = tile in rilievo della mappa (`y << 15 | x`), altrimenti dell'ospite.
pub type Obj = (i32, u32);

const TILE_BIT: u32 = 1 << 31;

/// Terreno, poi tile in rilievo e oggetti esterni in ordine di profondità.
/// `draw` disegna gli oggetti dell'ospite (personaggi, edifici, unità).
pub fn scene<S: Surface + ?Sized>(s: &mut S, p: &Project, m: &Map, iso: &Iso, frame: u32, mut objs: Vec<Obj>, mut draw: impl FnMut(&mut S, u32)) {
    ground(s, p, m, iso, frame);
    let (w, h, tw, th) = (s.width(), s.height(), iso.tw, iso.th());
    for y in 0..m.h as i32 {
        for x in 0..m.w as i32 {
            let ch = m.tiles[y as usize * m.w as usize + x as usize];
            if tall(p.tile_def(ch).0, th) == 0 {
                continue;
            }
            let (cx, cy) = iso.center(x, y);
            if cx < -tw || cx > w + tw || cy < -th || cy > h + th * 4 {
                continue;
            }
            objs.push(((x + y) * FX + FX, TILE_BIT | (y as u32) << 15 | x as u32));
        }
    }
    objs.sort_unstable_by_key(|o| (o.0, o.1 & TILE_BIT == 0));
    for (_, tag) in objs {
        if tag & TILE_BIT != 0 {
            raised(s, p, m, iso, (tag & 0x7FFF) as i32, (tag >> 15 & 0x7FFF) as i32, frame);
        } else {
            draw(s, tag);
        }
    }
}

/// Lato del rombo per uno schermo alto `h`.
pub fn tile_w(h: i32) -> i32 {
    ((h / 8).max(32)) & !3
}

/// Schermo di gioco RPG in vista isometrica: mappa, PNG, forzieri, cartelli e giocatore.
pub fn world<S: Surface + ?Sized>(s: &mut S, g: &Play, w: i32, h: i32) {
    let m = g.cur_map();
    let tw = tile_w(h);
    let (fx, fy) = match g.cam {
        Some((x, y)) => (x as i32 * FX + FX / 2, y as i32 * FX + FX / 2),
        None => {
            let (x, y) = g.player_px(FX);
            (x + FX / 2, y + FX / 2)
        }
    };
    let mut iso = Iso::centered(tw, w / 2, h / 2, fx, fy);
    iso.cut = Some((g.me.x as i32, g.me.y as i32));
    s.fill_rect(0, 0, w, h, 0x0B0D14);
    let mut objs: Vec<Obj> = Vec::with_capacity(m.things.len() + 1);
    for i in 0..m.things.len() {
        if g.visible(g.map, i) && !matches!(m.things[i].kind, ThingKind::Door { .. } | ThingKind::Trigger { .. }) {
            let (x, y) = g.thing_px(i, FX);
            objs.push((x + y + FX, i as u32));
        }
    }
    let (px, py) = g.player_px(FX);
    objs.push((px + py + FX, 0x7FFF_FFFF));
    let fig = tw * 5 / 8;
    let walking = |st: u8| st > 0 && st <= STEP / 2;
    let look = g.party.first().map(|h| h.look.as_str()).unwrap_or("eroe");
    scene(s, &g.proj, m, &iso, g.frame, objs, |s, tag| {
        if tag == 0x7FFF_FFFF {
            let (sx, sy) = iso.pt(px + FX / 2, py + FX / 2);
            ellipse(s, sx, sy, fig / 3, fig / 7, 0x000000, 70);
            art::figure(s, &g.proj, look, iso_dir(g.me.dir), walking(g.me.step), sx, sy, fig);
            return;
        }
        let i = tag as usize;
        let (x, y) = g.thing_px(i, FX);
        let (sx, sy) = iso.pt(x + FX / 2, y + FX / 2);
        let e = &g.ents[g.map][i];
        match &m.things[i].kind {
            ThingKind::Npc { look, .. } => {
                ellipse(s, sx, sy, fig / 3, fig / 7, 0x000000, 70);
                art::figure(s, &g.proj, look, iso_dir(e.dir), walking(e.step), sx, sy, fig);
            }
            ThingKind::Chest { .. } => art::chest(s, sx - fig / 3, sy - fig * 2 / 3, fig * 2 / 3, g.opened(g.map, i)),
            ThingKind::Sign { .. } => art::sign(s, sx - fig / 3, sy - fig * 2 / 3, fig * 2 / 3),
            _ => {}
        }
    });
    // Porte: segno luminoso sul pavimento.
    for (i, t) in m.things.iter().enumerate() {
        if matches!(t.kind, ThingKind::Door { .. }) && g.visible(g.map, i) {
            let a = 90 + (sin(g.frame as f32 * 0.1) * 50.0) as i32;
            diamond(s, &iso, t.x as i32, t.y as i32, 1, 1, 0, 0xFFE9A8, a.clamp(0, 255) as u8);
        }
    }
}

/// In vista iso "giù" sullo schermo è il basso a sinistra: i personaggi guardano dove vanno.
pub fn iso_dir(d: Dir) -> Dir {
    d
}

/// Anteprima isometrica di una mappa nell'editor: area (`x`, `y`, `w`, `h`), centrata sul cursore.
pub fn preview<S: Surface + ?Sized>(s: &mut S, p: &Project, m: &Map, x: i32, y: i32, w: i32, h: i32, cur: (i32, i32)) {
    let mut c = Clip { s, r: [x, y, x + w, y + h] };
    let tw = (h / 10).max(24) & !3;
    let iso = Iso::centered(tw, x + w / 2, y + h / 2, cur.0 * FX + FX / 2, cur.1 * FX + FX / 2);
    c.fill_rect(x, y, w, h, 0x0B0D14);
    let mut objs: Vec<Obj> = Vec::new();
    for (i, t) in m.things.iter().enumerate() {
        if matches!(t.kind, ThingKind::Npc { .. } | ThingKind::Chest { .. } | ThingKind::Sign { .. }) {
            objs.push(((t.x + t.y) as i32 * FX + FX, i as u32));
        }
    }
    let fig = tw * 5 / 8;
    scene(&mut c, p, m, &iso, 0, objs, |s, tag| {
        let t = &m.things[tag as usize];
        let (sx, sy) = iso.center(t.x as i32, t.y as i32);
        match &t.kind {
            ThingKind::Npc { look, .. } => art::figure(s, p, if look.is_empty() { "vecchio" } else { look }, Dir::Down, false, sx, sy, fig),
            ThingKind::Chest { .. } => art::chest(s, sx - fig / 3, sy - fig * 2 / 3, fig * 2 / 3, false),
            ThingKind::Sign { .. } => art::sign(s, sx - fig / 3, sy - fig * 2 / 3, fig * 2 / 3),
            _ => {}
        }
    });
    outline(&mut c, &iso, cur.0, cur.1, 1, 1, 0xFFFFFF, 2);
    let pulse = mix(0xFFFFFF, 0x7FC8FF, 128);
    art::text_shadow(&mut c, x + 12, y + h - tw / 2 - 8, (tw / 3).max(12), "Anteprima isometrica (I: torna alla vista piatta)", pulse);
}

/// Superficie ritagliata al rettangolo [x0, x1) × [y0, y1).
pub struct Clip<'a, S: Surface + ?Sized> {
    pub s: &'a mut S,
    pub r: [i32; 4],
}

impl<S: Surface + ?Sized> Surface for Clip<'_, S> {
    fn width(&self) -> i32 {
        self.r[2]
    }
    fn height(&self) -> i32 {
        self.r[3]
    }
    fn blend(&mut self, x: i32, y: i32, rgb: u32, a: u8) {
        if x >= self.r[0] && y >= self.r[1] && x < self.r[2] && y < self.r[3] {
            self.s.blend(x, y, rgb, a);
        }
    }
    fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, rgb: u32) {
        let (x0, y0) = (x.max(self.r[0]), y.max(self.r[1]));
        let (x1, y1) = ((x + w).min(self.r[2]), (y + h).min(self.r[3]));
        if x1 > x0 && y1 > y0 {
            self.s.fill_rect(x0, y0, x1 - x0, y1 - y0, rgb);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screen_to_cell_roundtrip() {
        let iso = Iso::centered(64, 400, 300, 5 * FX + 128, 7 * FX + 128);
        for (x, y) in [(0, 0), (5, 7), (12, 3), (3, 19)] {
            let (sx, sy) = iso.center(x, y);
            assert_eq!(iso.cell_at(sx, sy), (x, y));
            assert_eq!(iso.cell_at(sx + 10, sy + 2), (x, y));
        }
        assert_eq!(iso.center(5, 7), (400, 300));
    }
}
