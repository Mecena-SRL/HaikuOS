//! Rendering vettoriale: mappa isometrica di poligoni, edifici come figure vettoriali, HUD e menu
//! con testo vettoriale (`gui::vfont`). Legge soltanto lo stato di `Game`; nessuna immagine di base.

#[cfg(target_os = "none")]
use crate::mate::Mate as _;
use alloc::format;
use alloc::string::ToString;
use alloc::vec::Vec;
use crate::menu::Screen;
use crate::raster::{rgb, Frame, Rgb};
use crate::{Building, Game, Terrain};
use haiku_gui::layout::Rect;
use haiku_gui::palette::Tok;
use haiku_gui::render::Canvas;
use haiku_gui::vfont;

const RIVAL: Rgb = [200, 40, 40];
const GRASS: Rgb = [84, 160, 72];
const FOREST: Rgb = [34, 100, 46];
const MOUNTAIN: Rgb = [124, 124, 132];
const WATER: Rgb = [52, 98, 196];
const WHEAT: Rgb = [232, 200, 80];
const SKY_TOP: Rgb = [16, 22, 58];
const SKY_LOW: Rgb = [236, 128, 84];
const EVENING: Rgb = [255, 150, 80];
const SHADOW: Rgb = [0, 0, 0];
const SMOKE: Rgb = [206, 206, 216];
const CURSOR: Rgb = [255, 236, 140];

/// Losanga di una tessera, in unità locali: 100 di larghezza, 50 di altezza, centro in (0, 0).
const TILE: [(f32, f32); 4] = [(0.0, -25.0), (50.0, 0.0), (0.0, 25.0), (-50.0, 0.0)];

/// Sistema locale di una figura: origine al centro della tessera, scala `k` px per unità.
#[derive(Clone, Copy)]
struct Sprite {
    cx: f32,
    cy: f32,
    k: f32,
    tint: Option<Rgb>,
}

impl Sprite {
    fn pt(&self, x: f32, y: f32) -> (f32, f32) {
        (self.cx + x * self.k, self.cy + y * self.k)
    }

    fn col(&self, c: Rgb) -> Rgb {
        match self.tint {
            Some(t) => mix(c, t, 0.45),
            None => c,
        }
    }

    fn poly(&self, f: &mut Frame, pts: &[(f32, f32)], c: Rgb) {
        self.poly_a(f, pts, c, 1.0);
    }

    fn poly_a(&self, f: &mut Frame, pts: &[(f32, f32)], c: Rgb, a: f32) {
        let v: Vec<(f32, f32)> = pts.iter().map(|&(x, y)| self.pt(x, y)).collect();
        f.poly_a(&v, self.col(c), a);
    }

    fn disc(&self, f: &mut Frame, x: f32, y: f32, r: f32, c: Rgb, a: f32) {
        let (px, py) = self.pt(x, y);
        f.disc(px, py, r * self.k, c, a);
    }

    fn rect(&self, f: &mut Frame, x0: f32, y0: f32, x1: f32, y1: f32, c: Rgb) {
        self.poly(f, &[(x0, y0), (x1, y0), (x1, y1), (x0, y1)], c);
    }

    fn circle(&self, f: &mut Frame, x: f32, y: f32, r: f32, c: Rgb) {
        let (px, py) = self.pt(x, y);
        f.circle(px, py, r * self.k, self.col(c));
    }
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    core::array::from_fn(|k| (a[k] as f32 + (b[k] as f32 - a[k] as f32) * t) as u8)
}

fn shade(c: Rgb, d: i32) -> Rgb {
    c.map(|v| (v as i32 + d).clamp(0, 255) as u8)
}

fn terrain(f: &mut Frame, s: &Sprite, t: Terrain, d: i32) {
    match t {
        Terrain::Grass => s.poly(f, &TILE, shade(GRASS, d)),
        Terrain::Water => {
            s.poly(f, &TILE, shade(WATER, d));
            s.rect(f, -26.0, -6.0, -10.0, -4.5, [120, 170, 240]);
            s.rect(f, 8.0, 4.0, 24.0, 5.5, [120, 170, 240]);
        }
        Terrain::Forest => {
            s.poly(f, &TILE, shade(FOREST, d));
            for (x, y) in [(-22.0, -4.0), (8.0, -2.0), (-6.0, 8.0), (22.0, 6.0)] {
                tree(f, s, x, y);
            }
        }
        Terrain::Mountain => {
            s.poly(f, &TILE, shade(MOUNTAIN, d));
            s.poly(
                f,
                &[(-34.0, 6.0), (0.0, -30.0), (34.0, 6.0)],
                [150, 150, 160],
            );
            s.poly(f, &[(0.0, -30.0), (34.0, 6.0), (0.0, 8.0)], [100, 100, 110]);
            s.poly(
                f,
                &[
                    (-9.0, -14.0),
                    (0.0, -30.0),
                    (9.0, -14.0),
                    (4.0, -12.0),
                    (0.0, -17.0),
                    (-4.0, -12.0),
                ],
                [245, 245, 250],
            );
        }
    }
}

fn tree(f: &mut Frame, s: &Sprite, x: f32, y: f32) {
    s.rect(f, x - 2.0, y - 4.0, x + 2.0, y, [100, 64, 30]);
    s.poly(
        f,
        &[(x - 9.0, y - 4.0), (x + 9.0, y - 4.0), (x, y - 22.0)],
        [30, 120, 50],
    );
    s.poly(
        f,
        &[(x - 7.0, y - 12.0), (x + 7.0, y - 12.0), (x, y - 28.0)],
        [44, 140, 60],
    );
}

fn building(f: &mut Frame, s: &Sprite, b: Building) {
    match b {
        Building::House => {
            s.rect(f, -18.0, -22.0, 18.0, 0.0, [214, 170, 120]);
            s.poly(
                f,
                &[(-24.0, -21.0), (24.0, -21.0), (0.0, -44.0)],
                [170, 60, 50],
            );
            s.rect(f, -5.0, -12.0, 5.0, 0.0, [90, 50, 30]);
            s.rect(f, 8.0, -16.0, 14.0, -10.0, [255, 230, 120]);
        }
        Building::Farm => {
            s.rect(f, -28.0, 2.0, 28.0, 4.0, WHEAT);
            s.rect(f, -20.0, 8.0, 20.0, 10.0, WHEAT);
            s.rect(f, -16.0, -22.0, 14.0, -2.0, [170, 56, 44]);
            s.poly(
                f,
                &[(-20.0, -20.0), (18.0, -20.0), (-1.0, -38.0)],
                [240, 236, 226],
            );
            s.rect(f, -6.0, -12.0, 4.0, -2.0, [90, 40, 30]);
        }
        Building::Lumber => {
            s.rect(f, -18.0, -20.0, 16.0, -2.0, [138, 92, 48]);
            s.poly(
                f,
                &[(-22.0, -18.0), (20.0, -18.0), (-1.0, -34.0)],
                [96, 60, 30],
            );
            for (x, y) in [(22.0, -5.0), (30.0, -5.0), (26.0, -11.0)] {
                s.circle(f, x, y, 4.0, [196, 150, 90]);
            }
        }
        Building::Quarry => {
            s.poly(
                f,
                &[(-38.0, 0.0), (0.0, -10.0), (38.0, 0.0), (0.0, 10.0)],
                [70, 70, 78],
            );
            s.poly(
                f,
                &[(-22.0, -2.0), (-12.0, -20.0), (4.0, -22.0), (14.0, -4.0)],
                [150, 150, 160],
            );
            s.poly(
                f,
                &[(-4.0, -4.0), (6.0, -24.0), (22.0, -18.0), (26.0, -2.0)],
                [118, 118, 128],
            );
        }
        Building::Market => {
            s.rect(f, -20.0, -18.0, 20.0, -2.0, [236, 206, 140]);
            for i in 0..5 {
                let x0 = -24.0 + i as f32 * 9.6;
                let c = if i % 2 == 0 {
                    [236, 110, 190]
                } else {
                    [250, 250, 250]
                };
                s.poly(
                    f,
                    &[
                        (x0, -26.0),
                        (x0 + 9.6, -26.0),
                        (x0 + 9.6, -20.0),
                        (x0, -20.0),
                    ],
                    c,
                );
            }
            s.rect(f, -20.0, -8.0, 20.0, -2.0, [150, 100, 60]);
        }
        Building::Library => {
            s.rect(f, -22.0, -4.0, 22.0, 0.0, [170, 170, 180]);
            for i in 0..4 {
                let x = -16.0 + i as f32 * 10.6;
                s.rect(f, x, -26.0, x + 5.0, -4.0, [226, 226, 234]);
            }
            s.poly(
                f,
                &[(-24.0, -26.0), (24.0, -26.0), (0.0, -40.0)],
                [200, 190, 230],
            );
            s.rect(f, -24.0, -26.0, 24.0, -23.0, [120, 90, 220]);
        }
    }
}

/// Ombra morbida a due strati, spostata verso destra in basso (luce da sinistra-alto).
/// Cantiere: piazzola di legno con due montanti e una trave.
fn scaffold(f: &mut Frame, s: &Sprite) {
    let pad: Vec<(f32, f32)> = TILE.iter().map(|&(x, y)| (x * 0.62, y * 0.62)).collect();
    s.poly(f, &pad, [150, 110, 60]);
    for dx in [-18.0f32, 18.0] {
        s.rect(f, dx - 2.0, -34.0, dx + 2.0, -6.0, [110, 80, 40]);
    }
    s.rect(f, -20.0, -34.0, 20.0, -30.0, [200, 160, 90]);
}

/// Figura di un cittadino: corpo colorato, testa chiara, gambe scure.
/// Colture e animali di una fattoria (livello 4): filari di grano e una pecora nel campo.
fn colture(f: &mut Frame, s: &Sprite) {
    let grano: Rgb = [232, 200, 80];
    for dx in [-8.0f32, -2.0, 4.0] {
        s.line_local(f, dx - 16.0, 10.0, dx - 10.0, 4.0, grano);
    }
    let pecora = Sprite { k: s.k * 1.9, ..*s };
    sheep(f, &pecora, -26.0, 16.0);
}

fn person(f: &mut Frame, s: &Sprite, x: f32, y: f32, c: Rgb) {
    let skin: Rgb = [236, 190, 150];
    s.rect(f, x - 2.5, y - 13.0, x + 2.5, y - 4.0, c);
    s.disc(f, x, y - 16.0, 2.9, skin, 1.0);
    s.rect(f, x - 2.2, y - 4.0, x - 0.4, y, [40, 36, 46]);
    s.rect(f, x + 0.4, y - 4.0, x + 2.2, y, [40, 36, 46]);
}

impl Sprite {
    /// Segmento in coordinate locali della figura (spessore in unità locali).
    fn line_local(&self, f: &mut Frame, x0: f32, y0: f32, x1: f32, y1: f32, c: Rgb) {
        let (a, b) = (self.pt(x0, y0), self.pt(x1, y1));
        f.line(a, b, (1.6 * self.k).max(1.0), self.col(c));
    }
}

/// Pecora: corpo bianco con testa scura e zampe.
fn sheep(f: &mut Frame, s: &Sprite, x: f32, y: f32) {
    s.disc(f, x, y - 3.0, 3.6, [246, 244, 236], 1.0);
    s.disc(f, x + 3.2, y - 5.0, 1.6, [60, 52, 60], 1.0);
    s.rect(f, x - 2.4, y - 0.8, x - 1.4, y + 1.6, [60, 52, 60]);
    s.rect(f, x + 1.4, y - 0.8, x + 2.4, y + 1.6, [60, 52, 60]);
}

fn shadow(f: &mut Frame, s: &Sprite) {
    s.poly_a(
        f,
        &[(-36.0, 8.0), (-6.0, -6.0), (38.0, 4.0), (6.0, 20.0)],
        SHADOW,
        0.12,
    );
    s.poly_a(
        f,
        &[(-26.0, 6.0), (-4.0, -2.0), (30.0, 4.0), (8.0, 14.0)],
        SHADOW,
        0.22,
    );
}

/// Pennacchio di fumo: sfere grigie che salgono e si schiariscono.
fn smoke(f: &mut Frame, s: &Sprite, x: f32, y: f32) {
    for i in 0..4 {
        let fi = i as f32;
        s.disc(
            f,
            x + fi * 3.0,
            y - fi * 11.0,
            3.0 + fi * 2.5,
            SMOKE,
            0.42 - fi * 0.09,
        );
    }
}

/// Icona vettoriale di una risorsa: 0 cibo, 1 legno, 2 pietra, 3 oro, 4 popolazione.
fn icon(f: &mut Frame, kind: usize, cx: f32, cy: f32, r: f32) {
    match kind {
        0 => {
            f.circle(cx, cy, r, [230, 200, 70]);
            f.circle(cx, cy, r * 0.5, [250, 230, 150]);
        }
        1 => {
            f.quad(cx - r, cy - r * 0.4, 2.0 * r, r * 1.3, [140, 90, 40]);
            f.circle(cx - r, cy + r * 0.25, r * 0.4, [200, 150, 90]);
        }
        2 => f.poly(
            &[
                (cx - r, cy + r * 0.6),
                (cx - r * 0.6, cy - r * 0.6),
                (cx + r * 0.4, cy - r),
                (cx + r, cy + r * 0.4),
            ],
            [170, 170, 180],
        ),
        3 => {
            f.circle(cx, cy, r, [255, 200, 40]);
            f.circle(cx, cy, r * 0.6, [255, 236, 140]);
        }
        _ => {
            f.circle(cx, cy - r * 0.5, r * 0.35, [245, 245, 250]);
            f.poly(
                &[
                    (cx - r * 0.7, cy + r),
                    (cx + r * 0.7, cy + r),
                    (cx, cy - r * 0.1),
                ],
                [245, 245, 250],
            );
        }
    }
}

/// Disegna la città (terreno, poi edifici in ordine di profondità) e l'HUD in basso.
/// `w`×`h` è la risoluzione reale: la mappa si adatta alla parte sopra l'HUD.
pub fn render(g: &Game, w: usize, h: usize) -> Frame {
    render_region(g, w, h, (0.0, 0.0, g.map.w as f32, g.map.h as f32), false, 0)
}

/// Regione della mappa per un livello di zoom gerarchico: il livello 1 è la mappa intera,
/// ogni livello successivo prende il quadrante (2x2) che contiene la tessera (x, y).
pub fn level_region(mw: usize, mh: usize, level: u8, x: usize, y: usize) -> (f32, f32, f32, f32) {
    let (mut x0, mut x1, mut y0, mut y1) = (0.0, mw as f32, 0.0, mh as f32);
    let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
    for _ in 1..level.clamp(1, 4) {
        let (xm, ym) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        if px < xm { x1 = xm } else { x0 = xm }
        if py < ym { y1 = ym } else { y0 = ym }
    }
    (x0, y0, x1, y1)
}

/// La casella della mappa sotto il punto (`px`, `py`) di una vista intera `w`×`h`.
pub fn casella(g: &Game, w: usize, h: usize, px: f32, py: f32) -> Option<(usize, usize)> {
    let (mw, mh) = (g.map.w as f32, g.map.h as f32);
    let (wf, scene) = (w as f32, h as f32 - (h as f32 * 0.15).round());
    let tw = (2.0 * wf / (mw + mh)).min(scene / ((mw + mh) / 4.0 + 0.6)) * 0.96;
    let u = (px - wf / 2.0) / (tw / 2.0) + mw / 2.0 - mh / 2.0;
    let v = (py - scene / 2.0) / (tw / 4.0) + (mw + mh) / 2.0;
    let (x, y) = ((u + v) / 2.0, (v - u) / 2.0);
    (x >= 0.0 && y >= 0.0 && x < mw && y < mh).then(|| (x as usize, y as usize))
}

/// Vista di una regione della mappa (in coordinate di tessera) riempita sullo schermo.
/// Con `split` si disegna la suddivisione 2x2 della regione, con il conteggio per quadrante.
pub fn render_region(
    g: &Game,
    w: usize,
    h: usize,
    region: (f32, f32, f32, f32),
    split: bool,
    livello: u8,
) -> Frame {
    // Un tipo di elementi per livello: 1 regioni e strade, 2 quartieri e case,
    // 3 case singole (fumo, cantieri), 4 colture e animali.
    // Livello 0: vista di gioco normale, tutti gli elementi insieme.
    let livello = if livello == 0 { 0 } else { livello.clamp(1, 4) };
    let tutto = livello == 0;
    let (wf, hf) = (w as f32, h as f32);
    let hud = (hf * 0.15).round();
    let scene = hf - hud;
    let mut f = Frame::with_fill(w, h, rgb(Tok::T0));
    f.vgrad(0, scene as usize, SKY_TOP, SKY_LOW);
    // Nuvole: macchie morbide in cielo, posizione fissa e proporzionale alla scena.
    for (fx, fy, r) in [(0.12, 0.10, 46.0), (0.38, 0.06, 30.0), (0.70, 0.14, 56.0), (0.90, 0.05, 28.0)] {
        let (cx, cy, rr) = (wf * fx, hf * fy, r * hf / 480.0);
        f.disc(cx, cy, rr, [250, 240, 236], 0.30);
        f.disc(cx + rr * 0.9, cy + rr * 0.2, rr * 0.7, [250, 240, 236], 0.30);
        f.disc(cx - rr * 0.8, cy + rr * 0.25, rr * 0.6, [250, 240, 236], 0.30);
    }
    // Uccelli: segni a V fissi nel cielo, più piccoli in lontananza.
    let uccello: Rgb = [40, 36, 52];
    for j in 0..7 {
        let x = wf * (0.08 + 0.13 * j as f32);
        let y = hf * (0.16 + 0.035 * (j % 3) as f32);
        let r = (hf / 480.0) * (1.0 + 0.4 * (j % 2) as f32);
        f.line((x - 9.0 * r, y), (x, y + 4.0 * r), 2.0 * r, uccello);
        f.line((x, y + 4.0 * r), (x + 9.0 * r, y), 2.0 * r, uccello);
    }
    let (rx0, ry0, rx1, ry1) = region;
    let (rw, rh) = (rx1 - rx0, ry1 - ry0);
    // La regione occupa lo schermo: losanga larga (rw+rh)·tw/2, alta (rw+rh)·tw/4.
    let tw = (2.0 * wf / (rw + rh)).min(scene / ((rw + rh) / 4.0 + 0.6)) * 0.96;
    let th = tw / 2.0;
    let k = tw / 100.0;
    // Il centro della regione va al centro dello schermo.
    let (cxr, cyr) = ((rx0 + rx1) / 2.0, (ry0 + ry1) / 2.0);
    let ox = wf / 2.0 - (cxr - cyr) * tw / 2.0;
    let oy = scene / 2.0 - (cxr + cyr) * th / 2.0;
    // Centro della tessera (x, y): vertice alto della losanga più mezza altezza.
    let centre = |x: usize, y: usize| {
        (
            ox + (x as f32 - y as f32) * tw / 2.0,
            oy + (x as f32 + y as f32) * th / 2.0 + th / 2.0,
        )
    };
    for y in 0..g.map.h {
        for x in 0..g.map.w {
            let i = g.map.idx(x, y);
            let (cx, cy) = centre(x, y);
            let d = ((x * 7 + y * 13) % 9) as i32 - 4;
            let t = g.map.terrain(i).unwrap_or(Terrain::Grass);
            let s = Sprite {
                cx,
                cy,
                k,
                tint: None,
            };
            terrain(&mut f, &s, t, d);
            if (tutto || livello == 4) && t == Terrain::Grass && (x * 31 + y * 17) % 7 == 0 {
                // Fiori sparsi sull'erba: posizione fissa, uguali per entrambi gli imperi.
                s.disc(&mut f, 10.0, -6.0, 2.2, [250, 226, 236], 1.0);
                s.disc(&mut f, -12.0, 6.0, 1.8, [255, 240, 150], 1.0);
            }
            if (tutto || livello == 1) && g.map.vein(i) {
                // Vena di pietra: venature chiare sulla montagna.
                s.disc(&mut f, -8.0, -4.0, 4.0, [236, 226, 200], 1.0);
                s.disc(&mut f, 6.0, 2.0, 3.0, [236, 226, 200], 1.0);
                s.disc(&mut f, 0.0, 8.0, 2.5, [236, 226, 200], 1.0);
            }
        }
    }
    // Strade: una striscia di terra tra ogni coppia di case vicine (anche di imperi diversi).
    // Stessa regola per entrambi: si tracciano dove ci sono edifici su caselle adiacenti.
    let via: Rgb = [176, 136, 84];
    let edificio = |x: usize, y: usize| {
        let i = g.map.idx(x, y);
        g.player.building_at(i).is_some() || g.rival.building_at(i).is_some()
    };
    for y in 0..(if tutto || livello == 3 { g.map.h } else { 0 }) {
        for x in 0..g.map.w {
            if !edificio(x, y) {
                continue;
            }
            let (ax, ay) = centre(x, y);
            if x + 1 < g.map.w && edificio(x + 1, y) {
                let (bx, by) = centre(x + 1, y);
                f.line((ax, ay), (bx, by), 10.0 * k, via);
            }
            if y + 1 < g.map.h && edificio(x, y + 1) {
                let (bx, by) = centre(x, y + 1);
                f.line((ax, ay), (bx, by), 10.0 * k, via);
            }
        }
    }
    let mut order: Vec<(usize, usize)> = (0..g.map.h)
        .flat_map(|y| (0..g.map.w).map(move |x| (x, y)))
        .collect();
    order.sort_by_key(|&(x, y)| x + y);
    // Prima tutte le ombre (sul terreno), poi edifici in ordine di profondità, poi il fumo.
    for &(x, y) in &order {
        let i = g.map.idx(x, y);
        if g.player.building_at(i).is_some() || g.rival.building_at(i).is_some() {
            let (cx, cy) = centre(x, y);
            shadow(
                &mut f,
                &Sprite {
                    cx,
                    cy,
                    k,
                    tint: None,
                },
            );
        }
    }
    let mut chimneys: Vec<(Sprite, f32, f32)> = Vec::new();
    for &(x, y) in &order {
        let i = g.map.idx(x, y);
        let (cx, cy) = centre(x, y);
        let s = Sprite {
            cx,
            cy,
            k,
            tint: None,
        };
        if g.player.building_at(i).is_none() && g.rival.building_at(i).is_none() {
            if g.player.site_at(i).is_some() || g.rival.site_at(i).is_some() {
                if tutto || livello == 3 {
                    scaffold(&mut f, &s);
                }
            }
            continue;
        }
        let (b, tint) = match (g.player.building_at(i), g.rival.building_at(i)) {
            (Some(b), _) => (b, None),
            (None, Some(b)) => (b, Some(RIVAL)),
            _ => continue,
        };
        let s = Sprite { tint, ..s };
        // Livello 1 (regioni e strade): niente edifici. Livello 4 (colture e animali): solo fattorie.
        if livello == 1 {
            continue;
        }
        if livello == 4 {
            if b == Building::Farm {
                colture(&mut f, &s);
            }
            continue;
        }
        building(&mut f, &s, b);
        if tutto && b == Building::Farm {
            colture(&mut f, &s);
        }
        // Identità dell'impero: cerchio per il giocatore, rombo per l'IA (forma, non solo colore).
        let mark: Rgb = [246, 244, 236];
        if tutto || (2..=3).contains(&livello) {
            if tint.is_none() {
                s.disc(&mut f, -18.0, 10.0, 7.0, [30, 30, 40], 1.0);
                s.disc(&mut f, -18.0, 10.0, 5.0, mark, 1.0);
            } else {
                s.poly(&mut f, &[(-18.0, 1.0), (-11.0, 10.0), (-18.0, 19.0), (-25.0, 10.0)], [30, 30, 40]);
                s.poly(&mut f, &[(-18.0, 4.0), (-14.0, 10.0), (-18.0, 16.0), (-22.0, 10.0)], mark);
            }
        }
        if b == Building::House && (tutto || livello == 3) {
            // Abitante sul vialetto, colore dal seme della casa (stabile tra i fotogrammi).
            let c = if tint.is_some() { RIVAL } else { [46, 92, 200] };
            person(&mut f, &s, 15.0, 10.0 + (i % 3) as f32 * 2.0, c);
            // Una seconda figura su metà delle case, per dare più vita al quartiere.
            if i % 2 == 0 {
                person(&mut f, &s, 22.0, 14.0, mix(c, [255, 255, 255], 0.25));
            }
        }
        match b {
            Building::House => chimneys.push((s, 10.0, -44.0)),
            Building::Lumber => chimneys.push((s, 0.0, -36.0)),
            Building::Quarry => chimneys.push((s, 10.0, -22.0)),
            _ => {}
        }
    }
    // Suddivisione 2x2 della regione: linee sul terreno e conteggio per quadrante, per entrambi
    // gli imperi. Ogni livello di zoom ripete la stessa suddivisione su un quadrante più piccolo.
    if split && (tutto || livello <= 2) {
        const GRID: Rgb = [24, 24, 36];
        let proj = |x: f32, y: f32| (ox + (x - y) * tw / 2.0, oy + (x + y) * th / 2.0);
        let (xm, ym) = ((rx0 + rx1) / 2.0, (ry0 + ry1) / 2.0);
        let lw = (tw / 40.0).max(1.5);
        let segni = [
            ((xm, ry0), (xm, ry1)),
            ((rx0, ym), (rx1, ym)),
            ((rx0, ry0), (rx1, ry0)),
            ((rx0, ry1), (rx1, ry1)),
            ((rx0, ry0), (rx0, ry1)),
            ((rx1, ry0), (rx1, ry1)),
        ];
        for (a, b) in segni {
            f.line(proj(a.0, a.1), proj(b.0, b.1), lw, GRID);
        }
        let quadranti = [
            (rx0, ry0, "1"),
            (xm, ry0, "2"),
            (rx0, ym, "3"),
            (xm, ym, "4"),
        ];
        for (qx0, qy0, nome) in quadranti {
            let (qx1, qy1) = (qx0 + rw / 2.0, qy0 + rh / 2.0);
            let (mut pl, mut ri) = (0, 0);
            for y in 0..g.map.h {
                for x in 0..g.map.w {
                    let (cx, cy) = (x as f32 + 0.5, y as f32 + 0.5);
                    if cx < qx0 || cx >= qx1 || cy < qy0 || cy >= qy1 {
                        continue;
                    }
                    let i = g.map.idx(x, y);
                    if g.player.building_at(i).is_some() {
                        pl += 1;
                    } else if g.rival.building_at(i).is_some() {
                        ri += 1;
                    }
                }
            }
            let (lx, ly) = proj(qx0 + rw * 0.05, qy0 + rh * 0.12);
            let etichetta = format!("{nome} tu {pl} IA {ri}");
            f.text_px(lx as i32, ly as i32, (hf / 36.0) as i32, &etichetta, Tok::T3);
        }
    }
    // Cursore del giocatore: contorno della tessera selezionata.
    let (qx, qy) = g.cursor;
    let (cx, cy) = centre(qx, qy);
    let s = Sprite {
        cx,
        cy,
        k,
        tint: None,
    };
    let pts: Vec<(f32, f32)> = TILE.iter().map(|&(x, y)| s.pt(x, y)).collect();
    for j in 0..4 {
        f.line(pts[j], pts[(j + 1) % 4], (3.0 * k).max(2.0), CURSOR);
    }
    for (s, dx, dy) in chimneys.iter().filter(|_| tutto || livello == 3) {
        smoke(&mut f, &Sprite { tint: None, ..*s }, *dx, *dy);
    }
    // Luce della sera: velo caldo su tutta la scena (l'HUD viene disegnato dopo).
    f.tint(EVENING, 0.10);

    let nomi = [
        "",
        "1 · città: zone",
        "2 · quartieri",
        "3 · strade ed edifici",
        "4 · colture e animali",
    ];
    // Etichetta del livello, grande e su fondo scuro, leggibile a qualsiasi zoom.
    let px = (hf / 30.0) as i32;
    if livello > 0 {
        let larghezza = nomi[livello as usize].chars().count() as i32 * px * 6 / 10 + 24;
        f.fill(Rect::new(12, 12, larghezza, px * 2), Tok::T0);
        f.text_px(24, 12 + px / 2, px, nomi[livello as usize], Tok::T3);
    }
    hud_bar(&mut f, g, scene as i32, hud);
    f
}

fn hud_bar(f: &mut Frame, g: &Game, top: i32, hud: f32) {
    let w = f.w as i32;
    f.fill(Rect::new(0, top, w, hud as i32 + 1), Tok::T0);
    f.fill(
        Rect::new(0, top, w, (hud * 0.02).max(2.0) as i32),
        Tok::A(1),
    );
    let s = g.player.stock;
    let cell = w / 6;
    let label_px = (hud * 0.17).max(10.0) as i32;
    let value_px = (hud * 0.27).max(12.0) as i32;
    let r = hud * 0.2;
    // Stessa barra per entrambi gli imperi: qui mostra il giocatore, l'IA è nella riga in basso.
    let cells: [(&str, i32, [u8; 3]); 6] = [
        ("CIBO", s.food, [230, 200, 70]),
        ("LEGNO", s.wood, [140, 90, 40]),
        ("PIETRA", s.stone, [170, 170, 180]),
        ("ORO", s.gold, [255, 200, 40]),
        ("SAPERE", g.player.knowledge, [120, 200, 255]),
        ("POP", g.player.citizens as i32, [245, 245, 250]),
    ];
    for (n, (label, v, c)) in cells.iter().enumerate() {
        let x0 = n as i32 * cell + (hud * 0.25) as i32;
        let cy = top as f32 + hud * 0.42;
        match n {
            // Sapere: un libro azzurro; popolazione: l'icona della figura, come prima.
            4 => f.quad(x0 as f32, cy - r, r * 2.0, r * 2.0, [120, 200, 255]),
            5 => icon(f, 4, x0 as f32 + r, cy, r),
            _ => icon(f, n, x0 as f32 + r, cy, r),
        }
        let tx = x0 + (r * 2.0) as i32 + (hud * 0.2) as i32;
        vfont::draw_text(f, tx, top + (hud * 0.12) as i32, label_px, label, Tok::T2);
        let value = if n == 5 {
            format!("{}/{}", v, g.win_pop)
        } else {
            v.to_string()
        };
        vfont::draw_text(
            f,
            tx,
            top + (hud * 0.12) as i32 + label_px + 2,
            value_px,
            &value,
            Tok::T1,
        );
        // Barra sotto la cella: pop rispetto all'obiettivo, risorse su scala fissa.
        let frac = if n == 5 {
            *v as f32 / g.win_pop as f32
        } else {
            *v as f32 / 100.0
        };
        let bar_w = cell as f32 * 0.7 * frac.clamp(0.0, 1.0);
        f.quad(
            x0 as f32,
            top as f32 + hud - hud * 0.14,
            bar_w,
            hud * 0.06,
            *c,
        );
    }
    let info = format!("TURNO {}   IA {}", g.turns, g.rival.citizens);
    let size = label_px;
    let adv = vfont::advance(size, &info);
    f.fill(Rect::new(w - adv - 20, 4, adv + 16, size + 10), Tok::T0);
    vfont::draw_text(f, w - adv - 12, 8, size, &info, Tok::T2);
}

/// Il cartello di fine partita: esito e come ricominciare.
pub fn cartello(f: &mut Frame, esito: &str) {
    let scene = (f.h as f32 - (f.h as f32 * 0.15).round()) as usize;
    f.dim_rows(0, scene);
    let fs = ((f.h as f32 * 0.06).max(12.0)) as i32;
    let p = Rect::new(f.w as i32 / 5, f.h as i32 / 4, f.w as i32 * 3 / 5, fs * 4);
    f.fill(p, Tok::T0);
    f.text_px(p.x + fs, p.y + fs / 2, fs, esito, Tok::A(1));
    f.text_px(p.x + fs, p.y + fs * 2 + fs / 4, fs * 2 / 3, "Invio: nuova partita", Tok::T2);
}

/// Sovrappone il menu di avvio o di pausa: fondo scurito, pannello, titolo e voci (la prima selezionata).
pub fn overlay(f: &mut Frame, screen: Screen) {
    if screen == Screen::Play {
        return;
    }
    let scene = (f.h as f32 - (f.h as f32 * 0.15).round()) as usize;
    f.dim_rows(0, scene);
    let (title, rows): (&str, &[&str]) = match screen {
        Screen::Title => ("CITTA IMPERO", &["INIZIA", "ESCI"]),
        _ => ("PAUSA", &["RIPRENDI", "ESCI"]),
    };
    let fs = ((f.h as f32 * 0.06).max(12.0)) as i32;
    let row_h = fs * 2;
    let p = Rect::new(
        f.w as i32 / 4,
        f.h as i32 / 4,
        f.w as i32 / 2,
        fs * 3 + row_h * rows.len() as i32,
    );
    f.fill(p, Tok::T0);
    f.fill(Rect::new(p.x, p.y, p.w, (fs / 4).max(2)), Tok::A(1));
    vfont::draw_text(f, p.x + fs / 2, p.y + fs / 2, fs, title, Tok::A(1));
    for (i, label) in rows.iter().enumerate() {
        let y = p.y + fs * 2 + i as i32 * row_h;
        let (bg, fg) = if i == 0 {
            (Tok::T2, Tok::T0)
        } else {
            (Tok::T0, Tok::T2)
        };
        f.fill(Rect::new(p.x + fs / 4, y, p.w - fs / 2, row_h - fs / 4), bg);
        vfont::draw_text(f, p.x + fs, y + fs / 4, fs, label, fg);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scena_vettoriale_disegna_mappa_e_hud() {
        let g = Game::new(24, 12, 7);
        let f = render(&g, 800, 480);
        let fondo = rgb(Tok::T0);
        assert!(f.px.iter().any(|&p| p != fondo));
        // Striscia d'accento sopra l'HUD: prova che l'HUD è stato disegnato.
        assert!(f.px.contains(&rgb(Tok::A(1))));
    }

    /// Costo di un fotogramma: `cargo test --release -- --ignored --nocapture bench`.
    #[test]
    #[ignore]
    fn bench_frame() {
        let g = Game::new(24, 12, 1);
        let t = std::time::Instant::now();
        for _ in 0..20 {
            let mut f = render(&g, 1920, 1080);
            overlay(&mut f, Screen::Play);
            std::hint::black_box(&f);
        }
        println!(
            "BENCH citybuilder {:.1} ms/frame 1920x1080",
            t.elapsed().as_secs_f64() * 1e3 / 20.0
        );
    }
}
