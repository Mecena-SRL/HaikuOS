//! Disegno del preset `mostri`: creature generate da parametri (forma, colori, parti) o mascotte
//! di HaikuOS (`body=tanpo`), schermata di battaglia a carta e inchiostro (riquadri in alto come
//! intestazioni di una sfida, cerchi ensō sotto le creature, testo in basso e colonna di comandi
//! a linguette con icone: Mossa/Squadra/Zaino/Via), squadra, scheda, taccuino e deposito. Le misure sono in uno schermo virtuale 240×160 scalato su quello vero:
//! si legge uguale con lo stile `gba` e a piena risoluzione.

use crate::art::{self, dk, lt};
use crate::model::{Creature, Project, Status};
use crate::monster::{self, DPhase, Depot, Duel, FPage, Field, Mon, Screen, Side};
use crate::play::{Mode, Play};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::f32::consts::TAU;
use haiku_engine::raster::{cos, sin, Path, Surface};

// Carta di riso, inchiostro e vermiglio: i colori delle mascotte di HaikuOS.
const INK: u32 = 0x2A2533;
const PAPER: u32 = 0xF7F0E1;
const TEXT: u32 = 0x2A2533;
const SHADE: u32 = 0xCFC5AE;
const SEL: u32 = 0xE2452F;
const OUT: u32 = 0x1E2230;

// ---------------------------------------------------------------- creature

/// Penna: tracciato riusato, origine, scala, specchio orizzontale.
struct Pen<'a, S: Surface + ?Sized> {
    s: &'a mut S,
    p: Path,
    ox: f32,
    oy: f32,
    k: f32,
    fx: f32,
}

impl<S: Surface + ?Sized> Pen<'_, S> {
    fn x(&self, x: f32) -> f32 {
        self.ox + x * self.k * self.fx
    }
    fn y(&self, y: f32) -> f32 {
        self.oy + y * self.k
    }
    fn e(&mut self, x: f32, y: f32, rx: f32, ry: f32) {
        let (a, b) = (self.x(x), self.y(y));
        self.p.ellipse(a, b, rx * self.k, ry * self.k, false);
    }
    fn pg(&mut self, pts: &[(f32, f32)]) {
        let mut b = [(0f32, 0f32); 16];
        let n = pts.len().min(16);
        for i in 0..n {
            b[i] = (self.x(pts[i].0), self.y(pts[i].1));
        }
        self.p.polygon(&b[..n], false);
    }
    fn sg(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, w: f32) {
        let (a, b, c, d) = (self.x(x0), self.y(y0), self.x(x1), self.y(y1));
        self.p.segment(a, b, c, d, w * self.k);
    }
    fn go(&mut self, rgb: u32) {
        self.p.fill(self.s, rgb, 255);
        self.p.clear();
    }
    fn ga(&mut self, rgb: u32, a: u8) {
        self.p.fill(self.s, rgb, a);
        self.p.clear();
    }
}

/// Testa: centro e raggio, per forma (spazio di 32 unità, piedi in y = 0).
fn head(body: &str) -> (f32, f32, f32) {
    match body {
        "quad" => (0.0, -17.0, 7.5),
        "bird" => (0.0, -20.0, 6.0),
        "biped" => (0.0, -23.0, 6.5),
        "serpe" => (2.0, -21.0, 5.5),
        "bug" => (0.0, -15.0, 5.5),
        "roccia" => (0.0, -11.0, 9.0),
        "barca" => (0.0, -14.0, 5.5),
        "germoglio" => (0.0, -13.0, 6.5),
        _ => (0.0, -10.0, 9.0),
    }
}

/// Colori: quelli della specie o, se mancano, dall'elemento.
fn colors(p: &Project, c: &Creature) -> [u32; 3] {
    let el = p.element(&c.element).map(|e| e.color).filter(|&x| x != 0).unwrap_or(0x9A9AA8);
    let d = [el, lt(el, 120), 0x202028];
    let mut o = d;
    for i in 0..3 {
        if c.colors[i] != 0 {
            o[i] = c.colors[i];
        }
    }
    o
}

/// Sagoma del corpo e della testa, allargata di `g` unità (per il contorno).
fn silhouette<S: Surface + ?Sized>(q: &mut Pen<S>, body: &str, g: f32, t: f32) {
    let (hx, hy, hr) = head(body);
    match body {
        "quad" => {
            q.e(0.0, -8.0, 11.0 + g, 6.5 + g);
            for x in [-8.0, -3.5, 3.5, 8.0] {
                q.e(x, -2.2, 2.4 + g, 2.6 + g);
            }
        }
        "bird" => {
            q.e(0.0, -10.0, 7.0 + g, 8.0 + g);
            q.sg(-2.5, -3.0, -3.0, 0.0, 1.2 + 2.0 * g);
            q.sg(2.5, -3.0, 3.0, 0.0, 1.2 + 2.0 * g);
        }
        "biped" => {
            let x0 = q.x(-7.0).min(q.x(7.0));
            q.p.round_rect(x0 - g * q.k, q.y(-19.0) - g * q.k, 14.0 * q.k + 2.0 * g * q.k, 16.0 * q.k + 2.0 * g * q.k, 5.0 * q.k, false);
            q.e(-4.0, -1.8, 3.0 + g, 2.2 + g);
            q.e(4.0, -1.8, 3.0 + g, 2.2 + g);
            let sw = sin(t) * 1.2;
            q.e(-8.0, -12.0 + sw, 2.4 + g, 4.0 + g);
            q.e(8.0, -12.0 - sw, 2.4 + g, 4.0 + g);
        }
        "serpe" => {
            q.e(0.0, -3.5, 12.0 + g, 3.8 + g);
            q.e(-1.0, -8.5, 9.5 + g, 3.4 + g);
            q.e(0.5, -13.0, 7.0 + g, 3.0 + g);
            q.sg(1.0, -14.0, hx, hy, 5.0 + 2.0 * g);
        }
        "bug" => {
            q.e(0.0, -7.0, 9.5 + g, 6.0 + g);
            for (a, b) in [(-6.0, -9.0), (-7.5, -6.0), (-6.0, -3.0)] {
                q.sg(a, -5.0, b - 4.0, 0.0, 1.0 + 2.0 * g);
                q.sg(-a, -5.0, -b + 4.0, 0.0, 1.0 + 2.0 * g);
            }
        }
        "roccia" => {
            let pts = [(-11.0 - g, -3.0), (-9.0 - g, -15.0), (-3.0, -20.5 - g), (6.0, -19.0 - g), (11.5 + g, -11.0), (10.0 + g, -1.0), (0.0, 0.5 + g), (-8.0, 0.5 + g)];
            q.pg(&pts);
            return;
        }
        "barca" => {
            // Barchetta di carta: scafo e tre punte piegate (quella in mezzo più alta).
            let b = sin(t) * 0.5;
            let pts = [(-15.0 - g, -11.0 + b), (-10.5, -16.5 - g + b), (-6.5, -11.5 + b), (0.0, -25.0 - g * 1.4 + b), (6.5, -11.5 + b), (10.5, -16.5 - g + b), (15.0 + g, -11.0 + b), (9.5 + g * 0.6, -0.5 + g), (-9.5 - g * 0.6, -0.5 + g)];
            q.pg(&pts);
            return;
        }
        "germoglio" => {
            // Germoglio di bambù: cono di guaine con la punta un po' storta.
            let b = sin(t * 0.8) * 0.8;
            let pts = [(-10.0 - g, -0.5 + g), (-8.5 - g, -9.0), (-5.0 - g, -18.0), (b - 0.5, -28.0 - g * 1.4), (5.0 + g, -18.0), (8.5 + g, -9.0), (10.0 + g, -0.5 + g)];
            q.pg(&pts);
            return;
        }
        _ => {
            // blob: goccia morbida che respira.
            let b = sin(t) * 0.6;
            q.e(0.0, -9.0 - b / 2.0, 11.5 + g + b / 2.0, 9.0 + g + b);
            return;
        }
    }
    q.e(hx, hy, hr + g, hr + g);
}

/// Disegna la creatura `sp` centrata in basso su (cx, base), alta circa `size` px.
/// `back` = vista di schiena (la tua in battaglia); `t` anima respiro, ali e fiamme.
pub fn creature<S: Surface + ?Sized>(s: &mut S, p: &Project, sp: &str, cx: i32, base: i32, size: i32, back: bool, t: f32) {
    let Some(c) = p.creature(sp) else { return };
    // Creatura che è una mascotte di HaikuOS (`body=tanpo`): la sua figura, di fronte o di schiena.
    if crate::mascots::get(&c.body).is_some() {
        let dir = if back { crate::model::Dir::Up } else { crate::model::Dir::Down };
        crate::mascots::draw(s, p, &c.body, crate::mascots::Posa::Fermo, dir, cx, base, size, t * 1.2);
        return;
    }
    let col = colors(p, c);
    let has = |x: &str| c.parts.iter().any(|q| q == x);
    let body = c.body.as_str();
    let (hx, hy, hr) = head(body);
    let float = if has("striscia") {
        sin(t * 0.8) * 1.2 - 8.0
    } else if matches!(body, "bird" | "bug") || has("ali") {
        sin(t * 0.8) * 1.2 - 1.5
    } else {
        0.0
    };
    let mut q = Pen { s, p: Path::new(), ox: cx as f32, oy: base as f32, k: size as f32 / 32.0, fx: if back { -1.0 } else { 1.0 } };
    // Ombra a terra.
    q.e(0.0, 0.0, 11.0, 2.6);
    q.ga(0x000000, 60);
    q.oy += float * q.k;
    let flap = sin(t * 2.0) * 3.0;
    // Dietro: ali, coda, fiamma della coda.
    if has("ali") {
        let wy = if body == "bug" { -10.0 } else { hy + hr + 4.0 };
        for sx in [-1.0f32, 1.0] {
            q.pg(&[(sx * 4.0, wy), (sx * 17.0, wy - 9.0 - flap), (sx * 19.0, wy - 2.0 - flap / 2.0), (sx * 13.0, wy + 5.0), (sx * 5.0, wy + 4.0)]);
        }
        q.go(OUT);
        for sx in [-1.0f32, 1.0] {
            q.pg(&[(sx * 5.0, wy), (sx * 16.0, wy - 8.0 - flap), (sx * 18.0, wy - 2.0 - flap / 2.0), (sx * 12.5, wy + 4.0), (sx * 5.5, wy + 3.0)]);
        }
        q.go(if body == "bug" { lt(col[1], 60) } else { dk(col[0], 30) });
    }
    if has("coda") {
        let w = sin(t) * 1.5;
        // Coda per forma: alzata per i quadrupedi, a ventaglio per gli uccelli, bassa per gli altri.
        let (pts, wd): ([(f32, f32); 4], f32) = match body {
            "quad" => ([(6.0, -5.0), (12.0, -8.0), (15.0, -13.0 + w), (14.0, -18.0 + w)], 2.4),
            "bird" => ([(3.0, -5.0), (7.0, -3.5), (10.0, -2.5 + w / 3.0), (12.0, -1.5 + w / 3.0)], 3.4),
            _ => ([(5.0, -4.0), (10.0, -3.5), (13.5, -5.5 + w / 2.0), (15.0, -9.0 + w)], 2.6),
        };
        for k in 1..pts.len() {
            q.sg(pts[k - 1].0, pts[k - 1].1, pts[k].0, pts[k].1, wd + 1.4);
        }
        q.go(OUT);
        for k in 1..pts.len() {
            q.sg(pts[k - 1].0, pts[k - 1].1, pts[k].0, pts[k].1, wd);
        }
        q.go(if body == "bird" { dk(col[0], 25) } else { col[0] });
        if has("fiamma") {
            flame(&mut q, pts[3].0, pts[3].1, 1.0, t);
        }
    }
    if has("striscia") {
        // Biglietto appeso alla campanella: ondeggia col vento.
        let sw = sin(t * 1.3) * 1.5;
        q.pg(&[(-1.6, -2.0), (1.6, -2.0), (2.2 + sw, 8.0), (-1.0 + sw, 8.0)]);
        q.go(OUT);
        q.pg(&[(-1.0, -1.5), (1.0, -1.5), (1.6 + sw, 7.3), (-0.4 + sw, 7.3)]);
        q.go(0xF7F0E1);
        q.sg(0.0, 1.0, 0.4 + sw * 0.5, 4.0, 0.5);
        q.go(0xE2452F);
    }
    if has("vela") {
        let sw = sin(t) * 1.0;
        q.sg(0.0, -24.0, 0.0, -36.0, 1.6);
        q.go(OUT);
        q.pg(&[(1.0, -35.0), (12.0 + sw, -27.0), (1.0, -24.5)]);
        q.go(OUT);
        q.pg(&[(1.8, -33.6), (10.4 + sw, -27.2), (1.8, -25.6)]);
        q.go(col[1]);
        q.sg(0.0, -24.0, 0.0, -36.0, 0.8);
        q.go(0x6B3E26);
    }
    if has("pinne") {
        for sx in [-1.0f32, 1.0] {
            q.pg(&[(sx * 8.0, -9.0), (sx * 15.0, -13.0 - flap / 3.0), (sx * 13.0, -5.0)]);
        }
        q.go(dk(col[1], 20));
    }
    if has("chele") {
        for sx in [-1.0f32, 1.0] {
            q.sg(sx * 8.0, -8.0, sx * 13.0, -12.0, 2.4);
            q.e(sx * 14.5, -14.5, 3.6, 3.0);
        }
        q.go(OUT);
        for sx in [-1.0f32, 1.0] {
            q.e(sx * 14.5, -14.5, 2.8, 2.2);
            q.sg(sx * 8.0, -8.0, sx * 13.0, -12.0, 1.4);
        }
        q.go(col[0]);
    }
    if has("spine") {
        // Aculei dietro la schiena: spuntano a ventaglio intorno alla testa.
        for i in 0..5 {
            let a = -0.9 + i as f32 * 0.45;
            let (dx, dy) = (sin(a), -sin(a + 1.5708));
            let (bx, by) = (hx + dx * hr * 0.8, hy + dy * hr * 0.8);
            q.pg(&[(bx - dy * 2.6, by + dx * 2.6), (hx + dx * (hr + 6.0), hy + dy * (hr + 6.0)), (bx + dy * 2.6, by - dx * 2.6)]);
        }
        q.go(OUT);
        for i in 0..5 {
            let a = -0.9 + i as f32 * 0.45;
            let (dx, dy) = (sin(a), -sin(a + 1.5708));
            let (bx, by) = (hx + dx * hr * 0.8, hy + dy * hr * 0.8);
            q.pg(&[(bx - dy * 1.8, by + dx * 1.8), (hx + dx * (hr + 4.8), hy + dy * (hr + 4.8)), (bx + dy * 1.8, by - dx * 1.8)]);
        }
        q.go(dk(col[1], 15));
    }
    // Corpo con contorno.
    silhouette(&mut q, body, 0.9, t);
    q.go(OUT);
    silhouette(&mut q, body, 0.0, t);
    q.go(col[0]);
    // Volume: ombra in basso, luce in alto.
    q.e(0.0, -3.0, 9.0, 2.5);
    q.ga(0x000000, 40);
    if !back {
        // Pancia o muso più chiari.
        match body {
            "quad" => q.e(0.0, -14.0, 3.6, 2.6),
            "bird" | "biped" => q.e(0.0, if body == "bird" { -9.0 } else { -11.0 }, 4.5, 5.5),
            "serpe" => q.e(0.0, -8.5, 6.0, 2.0),
            "bug" => q.e(0.0, -6.0, 6.0, 3.5),
            "roccia" => q.e(0.0, -6.0, 6.0, 3.0),
            "barca" => q.pg(&[(-12.5, -9.5), (12.5, -9.5), (8.5, -2.0), (-8.5, -2.0)]),
            "germoglio" => q.e(0.0, -5.0, 6.0, 3.5),
            _ => q.e(0.0, -5.0, 7.0, 4.0),
        }
        q.go(if has("cappello") { lt(col[0], 50) } else { col[1] });
    } else {
        q.e(0.0, hy - 1.0, hr * 0.7, hr * 0.5);
        q.ga(0xFFFFFF, 40);
    }
    if body == "barca" {
        // Pieghe della carta: le diagonali dello scafo.
        for sx in [-1.0f32, 1.0] {
            q.sg(sx * 6.5, -11.5, sx * 2.0, -2.0, 0.5);
            q.sg(sx * 10.5, -16.5, sx * 9.0, -10.5, 0.5);
        }
        q.ga(OUT, 120);
    }
    if body == "germoglio" {
        // Guaine: archi d'inchiostro sovrapposti.
        for (y, w) in [(-8.0f32, 8.0f32), (-16.0, 5.5), (-22.5, 3.0)] {
            q.pg(&[(-w, y + 1.2), (0.0, y - 1.5), (w, y + 1.2), (w, y + 2.2), (0.0, y - 0.5), (-w, y + 2.2)]);
        }
        q.ga(dk(col[0], 60), 200);
    }
    if has("guscio") {
        q.e(0.0, -9.0, 10.5, 6.5);
        q.go(OUT);
        q.e(0.0, -9.3, 9.6, 5.8);
        q.go(dk(col[0], 40));
        q.e(-2.0, -11.0, 4.0, 2.0);
        q.ga(0xFFFFFF, 60);
    }
    // Testa: parti sopra.
    let ty = hy - hr;
    if has("orecchie") {
        for sx in [-1.0f32, 1.0] {
            q.pg(&[(sx * (hr * 0.25), ty + 2.0), (sx * (hr * 0.9 + 2.0), ty - 6.0), (sx * (hr * 0.95), ty + 3.0)]);
        }
        q.go(OUT);
        for sx in [-1.0f32, 1.0] {
            q.pg(&[(sx * (hr * 0.4), ty + 2.0), (sx * (hr * 0.85 + 1.5), ty - 4.5), (sx * (hr * 0.85), ty + 2.5)]);
        }
        q.go(col[0]);
        if !back {
            for sx in [-1.0f32, 1.0] {
                q.pg(&[(sx * (hr * 0.55), ty + 2.0), (sx * (hr * 0.85 + 0.8), ty - 2.8), (sx * (hr * 0.8), ty + 2.2)]);
            }
            q.go(col[1]);
        }
    }
    if has("corna") {
        for sx in [-1.0f32, 1.0] {
            q.pg(&[(hx + sx * hr * 0.35, ty + 2.0), (hx + sx * hr * 0.75, ty - 5.5), (hx + sx * hr * 0.75, ty + 2.5)]);
        }
        q.go(0xF0E6D0);
    }
    if has("cresta") {
        for i in 0..3 {
            let x = hx - 2.0 + i as f32 * 2.0;
            q.pg(&[(x - 1.3, ty + 1.0), (x, ty - 3.5 + (i % 2) as f32), (x + 1.3, ty + 1.0)]);
        }
        q.go(col[2]);
    }
    if has("foglia") {
        q.sg(hx, ty + 0.5, hx + 1.0, ty - 3.0, 0.8);
        q.go(0x3A6A20);
        q.pg(&[(hx + 1.0, ty - 3.0), (hx + 4.0, ty - 8.0 + flap / 4.0), (hx + 8.0, ty - 6.0), (hx + 5.0, ty - 2.5)]);
        q.go(0x4CAF50);
    }
    if has("antenne") {
        for sx in [-1.0f32, 1.0] {
            q.sg(hx + sx * 2.0, ty + 1.0, hx + sx * 5.0, ty - 5.0, 0.7);
            q.e(hx + sx * 5.0, ty - 5.5, 1.2, 1.2);
        }
        q.go(col[2]);
    }
    if has("cappello") {
        let (cy, rx) = (ty + 3.0, hr + 4.0);
        q.pg(&[(-rx - 0.8, cy + 0.8), (-rx * 0.7, cy - 6.5), (0.0, cy - 9.0), (rx * 0.7, cy - 6.5), (rx + 0.8, cy + 0.8)]);
        q.go(OUT);
        q.pg(&[(-rx, cy), (-rx * 0.68, cy - 5.8), (0.0, cy - 8.2), (rx * 0.68, cy - 5.8), (rx, cy)]);
        q.go(col[1]);
        for (a, b) in [(-4.0, -4.0), (3.5, -5.5), (0.0, -2.0)] {
            q.e(a, cy + b, 1.4, 1.0);
        }
        q.go(0xFFF4E0);
    }
    if has("bordo") {
        // Orlo di vaso o di forno: ellisse scura con la bocca accesa.
        let (by, rx) = (ty + 1.5, hr * 0.75);
        q.e(hx, by, rx + 0.9, 2.6);
        q.go(OUT);
        q.e(hx, by, rx, 1.9);
        q.go(dk(col[0], 45));
        q.e(hx, by + 0.3, rx * 0.7, 1.1);
        q.go(0xFF8A3A);
    }
    if has("fiamma") && !has("coda") {
        flame(&mut q, hx, ty - 1.0, 0.9, t);
    }
    if !back {
        face(&mut q, body, col, hx, hy, hr, t);
    }
}

fn flame<S: Surface + ?Sized>(q: &mut Pen<S>, x: f32, y: f32, k: f32, t: f32) {
    let f = sin(t * 3.0) * 0.8;
    q.pg(&[(x - 3.0 * k, y + 1.0), (x - 2.0 * k, y - 4.0 * k), (x + f, y - 8.0 * k), (x + 2.0 * k, y - 4.0 * k), (x + 3.0 * k, y + 1.0)]);
    q.go(0xFF7A1E);
    q.pg(&[(x - 1.5 * k, y + 0.5), (x - f / 2.0, y - 5.0 * k), (x + 1.5 * k, y + 0.5)]);
    q.go(0xFFE15A);
}

/// Occhi, becco e bocca.
fn face<S: Surface + ?Sized>(q: &mut Pen<S>, body: &str, col: [u32; 3], hx: f32, hy: f32, hr: f32, t: f32) {
    // t = fotogrammi/10: battito di 8 fotogrammi ogni 5 secondi circa.
    let blink = (t * 10.0) as i32 % 300 >= 292;
    let (ex, ey) = (hr * 0.4, hy - hr * 0.1);
    for sx in [-1.0f32, 1.0] {
        if blink {
            q.sg(hx + sx * ex - 1.2, ey, hx + sx * ex + 1.2, ey, 0.6);
        } else {
            q.e(hx + sx * ex, ey, 1.6, 2.0);
        }
    }
    q.go(OUT);
    if !blink {
        for sx in [-1.0f32, 1.0] {
            q.e(hx + sx * ex, ey + 0.2, 1.1, 1.5);
        }
        q.go(if col[2] == 0x202028 || col[2] == 0x202020 { 0x202028 } else { col[2] });
        for sx in [-1.0f32, 1.0] {
            q.e(hx + sx * ex - 0.4, ey - 0.7, 0.5, 0.5);
        }
        q.go(0xFFFFFF);
    }
    match body {
        "bird" => {
            q.pg(&[(hx - 1.6, hy + 1.5), (hx, hy + 4.5), (hx + 1.6, hy + 1.5)]);
            q.go(0xF2A33A);
        }
        _ => {
            q.sg(hx - 1.4, hy + hr * 0.45, hx + 1.4, hy + hr * 0.45, 0.6);
            q.go(OUT);
        }
    }
}

// ---------------------------------------------------------------- misure

/// Schermo virtuale 240×160.
#[derive(Clone, Copy)]
struct V {
    sx: f32,
    sy: f32,
    k: f32,
}

impl V {
    fn new(w: i32, h: i32) -> V {
        let (sx, sy) = (w as f32 / 240.0, h as f32 / 160.0);
        V { sx, sy, k: sx.min(sy) }
    }
    fn x(&self, v: f32) -> i32 {
        (v * self.sx) as i32
    }
    fn y(&self, v: f32) -> i32 {
        (v * self.sy) as i32
    }
    fn s(&self, v: f32) -> i32 {
        ((v * self.k) as i32).max(1)
    }
}

/// Foglio di carta di riso: bordo a inchiostro, ombra sfalsata in basso a destra, angoli appena
/// smussati (come un biglietto appoggiato sul tavolo).
fn boxy<S: Surface + ?Sized>(s: &mut S, v: V, x: f32, y: f32, w: f32, h: f32) {
    let (x0, y0, x1, y1) = (v.x(x), v.y(y), v.x(x + w), v.y(y + h));
    let (r, o, b) = (v.s(1.5), v.s(2.0), v.s(1.2));
    art::round_rect(s, x0 + o, y0 + o, x1 - x0, y1 - y0, r, INK, 80);
    art::round_rect(s, x0, y0, x1 - x0, y1 - y0, r, INK, 255);
    art::round_rect(s, x0 + b, y0 + b, x1 - x0 - 2 * b, y1 - y0 - 2 * b, r, PAPER, 255);
}

fn txt<S: Surface + ?Sized>(s: &mut S, v: V, x: f32, y: f32, size: f32, t: &str, rgb: u32) -> i32 {
    art::text(s, v.x(x), v.y(y), v.s(size), t, rgb)
}

/// Cursore: un piccolo sigillo vermiglio a rombo.
fn arrow<S: Surface + ?Sized>(s: &mut S, v: V, x: f32, y: f32) {
    let mut p = Path::new();
    let k = v.k;
    let (a, b) = (v.x(x) as f32 + 2.5 * k, v.y(y) as f32 + 3.5 * k);
    p.polygon(&[(a, b - 3.2 * k), (a + 3.2 * k, b), (a, b + 3.2 * k), (a - 3.2 * k, b)], false);
    p.fill(s, SEL, 255);
}

/// Barra dei PV a pennellata: verde bambù, ocra, vermiglio.
fn hp_bar<S: Surface + ?Sized>(s: &mut S, v: V, x: f32, y: f32, w: f32, hp: i32, max: i32) {
    let (x0, y0, ww, hh) = (v.x(x), v.y(y), v.x(x + w) - v.x(x), v.s(4.0));
    let r = (hh / 2).max(1);
    art::round_rect(s, x0 - v.s(1.0), y0 - v.s(1.0), ww + 2 * v.s(1.0), hh + 2 * v.s(1.0), r + v.s(1.0), INK, 255);
    art::round_rect(s, x0, y0, ww, hh, r, 0xDDD3BC, 255);
    let f = if max > 0 { (hp.clamp(0, max) as i64 * ww as i64 / max as i64) as i32 } else { 0 };
    let c = if hp * 2 > max {
        0x6FAE45
    } else if hp * 5 > max {
        0xE0A830
    } else {
        0xE2452F
    };
    if f > 0 {
        art::round_rect(s, x0, y0, f, hh, r.min(f / 2).max(1), c, 255);
        s.fill_rect(x0 + r / 2, y0 + hh / 4, (f - r).max(0), (hh / 4).max(1), lt(c, 70));
    }
}

fn status_tag<S: Surface + ?Sized>(s: &mut S, v: V, x: f32, y: f32, st: Status) {
    let (t, c) = match st {
        Status::None => return,
        Status::Veleno => ("VEL", 0xA050C0),
        Status::Sonno => ("SON", 0x8890A8),
        Status::Brucia => ("BRU", 0xE86030),
    };
    art::round_rect(s, v.x(x), v.y(y), v.s(20.0), v.s(9.0), v.s(2.0), c, 255);
    txt(s, v, x + 2.5, y + 0.5, 7.5, t, 0xFFFFFF);
}

fn element_tag<S: Surface + ?Sized>(s: &mut S, p: &Project, v: V, x: f32, y: f32, el: &str) {
    let (name, c) = match p.element(el) {
        Some(e) => (e.name.as_str(), if e.color == 0 { 0x9A9AA8 } else { e.color }),
        None => ("Neutro", 0x9A9AA8),
    };
    let w = art::text_w(v.s(7.5), name) + v.s(6.0);
    art::round_rect(s, v.x(x), v.y(y), w, v.s(10.0), v.s(3.0), dk(c, 30), 255);
    art::text(s, v.x(x) + v.s(3.0), v.y(y + 1.0), v.s(7.5), name, 0xFFFFFF);
}

/// Spezza il testo in righe larghe al massimo `max` unità virtuali.
fn wrap(v: V, size: f32, t: &str, max: f32) -> Vec<String> {
    let (sz, mw) = (v.s(size), v.x(max));
    let mut out = Vec::new();
    let mut line = String::new();
    for w in t.split(' ') {
        let try_ = if line.is_empty() { String::from(w) } else { format!("{line} {w}") };
        if art::text_w(sz, &try_) > mw && !line.is_empty() {
            out.push(core::mem::replace(&mut line, String::from(w)));
        } else {
            line = try_;
        }
    }
    out.push(line);
    out
}

// ---------------------------------------------------------------- battaglia

/// Carta e inchiostro: cielo color carta, monti a lavatura d'inchiostro, prato chiaro e un cerchio
/// ensō tracciato a pennello sotto ogni creatura.
fn scene<S: Surface + ?Sized>(s: &mut S, v: V, w: i32, h: i32) {
    let horizon = v.y(72.0);
    art::gradient_rect(s, 0, 0, w, horizon, 0, 0xF6F0E0, 0xDCE5E0, 255);
    // Due catene di monti, la lontana più chiara.
    for (base, amp, col, ph) in [(60.0f32, 16.0f32, 0xC3CAC6u32, 0.0f32), (70.0, 11.0, 0x97A39F, 2.1)] {
        let mut pts = [(0f32, 0f32); 16];
        for (i, p) in pts.iter_mut().enumerate().take(14) {
            let x = i as f32 * 240.0 / 12.0 - 10.0;
            let hgt = amp * (0.55 + 0.45 * sin(x * 0.05 + ph) * sin(x * 0.021 + ph * 1.7));
            *p = (v.x(x) as f32, v.y(base - hgt) as f32);
        }
        pts[14] = (w as f32 + 4.0, horizon as f32 + 1.0);
        pts[15] = (-4.0, horizon as f32 + 1.0);
        let mut p = Path::new();
        p.polygon(&pts, false);
        p.fill(s, col, 200);
    }
    s.fill_rect(0, horizon, w, h - horizon, 0xE4E9CF);
    // Ciuffi d'erba a pennello.
    let mut p = Path::new();
    for i in 0..14 {
        let (x, y) = ((i * 37 % 230) as f32 + 5.0, 78.0 + (i * 23 % 30) as f32);
        p.segment(v.x(x) as f32, v.y(y) as f32, v.x(x + 3.0) as f32, v.y(y - 3.0) as f32, v.k * 0.8);
        p.segment(v.x(x + 3.0) as f32, v.y(y) as f32, v.x(x + 5.0) as f32, v.y(y - 2.0) as f32, v.k * 0.6);
    }
    p.fill(s, 0x9DB07A, 255);
    enso(s, v, 176.0, 88.0, 40.0, 8.0);
    enso(s, v, 62.0, 121.0, 52.0, 11.0);
}

/// Cerchio ensō: anello di pennello che s'ingrossa e resta aperto, su un'ombra di lavatura.
fn enso<S: Surface + ?Sized>(s: &mut S, v: V, cx: f32, cy: f32, rx: f32, ry: f32) {
    let mut p = Path::new();
    p.ellipse(v.x(cx) as f32, v.y(cy) as f32, rx * v.sx, ry * v.sy, false);
    p.fill(s, 0xC9D2B0, 255);
    p.clear();
    let n = 30;
    let pt = |a: f32| (v.x(cx) as f32 + cos(a) * rx * v.sx, v.y(cy) as f32 + sin(a) * ry * v.sy);
    for i in 0..n - 3 {
        let (a0, a1) = (-0.6 + i as f32 * TAU / n as f32, -0.6 + (i + 1) as f32 * TAU / n as f32);
        let (p0, p1) = (pt(a0), pt(a1));
        p.segment(p0.0, p0.1, p1.0, p1.1, (0.8 + 2.2 * i as f32 / n as f32) * v.k);
    }
    p.fill(s, INK, 190);
}

/// Riquadro di una creatura: nome, livello, stato, barra dei PV (e numeri e PE per la tua).
/// La linguetta colorata sul lato dice di chi è: vermiglia la tua, inchiostro l'avversario.
fn info<S: Surface + ?Sized>(s: &mut S, v: V, x: f32, y: f32, sd: &Side, hp: i32, mine: bool) {
    let (w, h) = (106.0, if mine { 34.0 } else { 26.0 });
    boxy(s, v, x, y, w, h);
    let tx = if mine { x + 1.2 } else { x + w - 4.2 };
    s.fill_rect(v.x(tx), v.y(y + 1.2), v.s(3.0), v.y(y + h - 1.2) - v.y(y + 1.2), if mine { SEL } else { INK });
    let x = if mine { x + 3.0 } else { x };
    txt(s, v, x + 6.0, y + 3.0, 10.0, &sd.name, TEXT);
    let lv = format!("Liv.{}", sd.lv);
    let lw = art::text_w(v.s(8.0), &lv);
    art::text(s, v.x(x + 98.0) - lw, v.y(y + 4.5), v.s(8.0), &lv, 0x6A6070);
    status_tag(s, v, x + 56.0, y + 4.0, sd.st);
    txt(s, v, x + 6.0, y + 15.5, 7.0, "PV", 0x6A6070);
    hp_bar(s, v, x + 19.0, y + 17.0, 79.0, hp, sd.max);
    if mine {
        let n = format!("{}/{}", hp.max(0), sd.max);
        let nw = art::text_w(v.s(8.0), &n);
        art::text(s, v.x(x + 98.0) - nw, v.y(y + 22.5), v.s(8.0), &n, TEXT);
        let (bx, by, bw) = (v.x(x + 6.0), v.y(y + 30.0), v.x(x + 60.0) - v.x(x + 6.0));
        s.fill_rect(bx, by, bw, v.s(1.5), SHADE);
        s.fill_rect(bx, by, bw * sd.xp.clamp(0, 100) / 100, v.s(1.5), 0x3E6FB0);
    }
}

/// Cartiglio della cattura: striscia di carta con il sigillo, che trema a terra.
fn cartiglio<S: Surface + ?Sized>(s: &mut S, v: V, x: f32, y: f32, t: f32) {
    let k = v.k;
    let wob = sin(t * 3.0) * 0.12;
    let (cx, cy) = (v.x(x) as f32, v.y(y) as f32);
    let (hw, hh) = (6.0 * k, 13.0 * k);
    let rot = |dx: f32, dy: f32| (cx + dx * cos(wob) - dy * sin(wob), cy + dx * sin(wob) + dy * cos(wob));
    let mut p = Path::new();
    p.ellipse(cx, cy + hh, 9.0 * k, 2.2 * k, false);
    p.fill(s, 0x000000, 50);
    p.clear();
    let quad = |p: &mut Path, a: f32, b: f32| p.polygon(&[rot(-a, -b), rot(a, -b), rot(a, b), rot(-a, b)], false);
    quad(&mut p, hw + k, hh + k);
    p.fill(s, INK, 255);
    p.clear();
    quad(&mut p, hw, hh);
    p.fill(s, PAPER, 255);
    p.clear();
    // Tre righe d'inchiostro (un haiku) e il sigillo vermiglio.
    for i in 0..3 {
        let dy = -hh * 0.55 + i as f32 * 4.0 * k;
        let l = if i == 1 { hw * 0.7 } else { hw * 0.5 };
        let (a, b) = (rot(-l, dy), rot(l, dy));
        p.segment(a.0, a.1, b.0, b.1, 1.1 * k);
    }
    p.fill(s, INK, 230);
    p.clear();
    let c = rot(0.0, hh * 0.55);
    p.polygon(&[(c.0 - 3.0 * k, c.1 - 3.0 * k), (c.0 + 3.0 * k, c.1 - 3.0 * k), (c.0 + 3.0 * k, c.1 + 3.0 * k), (c.0 - 3.0 * k, c.1 + 3.0 * k)], false);
    p.fill(s, SEL, 255);
}

/// Schermata di battaglia: i due riquadri in alto come le intestazioni di una sfida scritta,
/// avversario a destra sul suo ensō, la tua creatura di schiena a sinistra; in basso il testo
/// e, a destra, la colonna dei comandi a linguette con icone a inchiostro.
pub fn duel<S: Surface + ?Sized>(s: &mut S, g: &Play, d: &Duel, w: i32, h: i32) {
    let p = &g.proj;
    let v = V::new(w, h);
    let t = g.frame as f32 * 0.1;
    scene(s, v, w, h);
    let sn = &d.cur;
    if sn.ball {
        cartiglio(s, v, 176.0, 74.0, t);
    } else if !sn.foe.out {
        creature(s, p, &sn.foe.sp, v.x(176.0), v.y(88.0), v.s(46.0), false, t);
    }
    if !sn.me.out {
        creature(s, p, &sn.me.sp, v.x(62.0), v.y(122.0), v.s(62.0), true, t + 1.7);
    }
    info(s, v, 6.0, 6.0, &sn.me, d.shown[0], true);
    info(s, v, 128.0, 6.0, &sn.foe, d.shown[1], false);
    let opts = d.options(p);
    match (d.text(), &d.phase) {
        (Some(tx), _) => {
            boxy(s, v, 4.0, 112.0, 232.0, 44.0);
            for (i, l) in wrap(v, 10.0, tx, 214.0).iter().take(2).enumerate() {
                txt(s, v, 12.0, 119.0 + i as f32 * 15.0, 10.0, l, TEXT);
            }
            if (g.frame / 20) % 2 == 0 {
                arrow(s, v, 224.0, 145.0);
            }
        }
        (None, DPhase::Main(c)) => {
            boxy(s, v, 4.0, 112.0, 160.0, 44.0);
            let q = format!("Cosa farà {}?", sn.me.name);
            for (i, l) in wrap(v, 10.0, &q, 144.0).iter().take(2).enumerate() {
                txt(s, v, 12.0, 119.0 + i as f32 * 15.0, 10.0, l, TEXT);
            }
            column(s, v, 170.0, 100.0, &opts, *c);
        }
        (None, DPhase::Moves(c)) => {
            boxy(s, v, 4.0, 112.0, 160.0, 44.0);
            let m = &d.team[d.me];
            for (i, name) in g_moves(p, d).iter().enumerate().take(4) {
                let y = 115.0 + i as f32 * 10.0;
                let el = m.moves.get(i).and_then(|(id, _)| p.skill(id)).and_then(|k| p.element(&k.element)).map(|e| e.color).unwrap_or(0x9A9AA8);
                s.fill_rect(v.x(20.0), v.y(y + 2.0), v.s(3.0), v.s(6.0), el);
                if i == *c {
                    arrow(s, v, 9.0, y + 1.0);
                }
                txt(s, v, 27.0, y, 9.0, name, if i == *c { SEL } else { TEXT });
            }
            boxy(s, v, 170.0, 112.0, 66.0, 44.0);
            if let Some((id, pp)) = m.moves.get(*c) {
                let ln = format!("Usi {}/{}", pp, monster::max_pp(p, id));
                txt(s, v, 177.0, 118.0, 9.0, &ln, if *pp == 0 { SEL } else { TEXT });
                let el = p.skill(id).map(|k| k.element.as_str()).unwrap_or("");
                element_tag(s, p, v, 177.0, 136.0, el);
            }
        }
        (None, DPhase::Team { forced, .. }) => {
            let title = if *forced { "Chi mandi in campo?" } else { "Scegli una creatura." };
            team_screen(s, g, v, &d.team, Some(d.cursor()), Some(d.me), title, w, h);
        }
        (None, DPhase::Target { .. }) => team_screen(s, g, v, &d.team, Some(d.cursor()), Some(d.me), "Su chi lo usi?", w, h),
        (None, DPhase::Bag(c)) => {
            boxy(s, v, 4.0, 112.0, 232.0, 44.0);
            txt(s, v, 12.0, 119.0, 10.0, "Cosa prendi dallo zaino?", TEXT);
            let n = opts.len() as f32;
            boxy(s, v, 120.0, 38.0, 116.0, 14.0 * n + 12.0);
            list(s, v, 130.0, 44.0, 14.0, &opts, Some(*c), 10.0);
        }
        (None, DPhase::End) => {}
    }
}

fn g_moves(p: &Project, d: &Duel) -> Vec<String> {
    d.team[d.me].moves.iter().map(|(id, _)| p.skill(id).map(|s| s.name.clone()).unwrap_or_else(|| id.clone())).collect()
}

/// Colonna dei comandi: quattro linguette di carta con un'icona a inchiostro; quella scelta è
/// vermiglia e sporge a sinistra.
fn column<S: Surface + ?Sized>(s: &mut S, v: V, x: f32, y: f32, items: &[String], cur: usize) {
    let (w, rh) = (66.0, 14.0);
    for (i, it) in items.iter().enumerate().take(4) {
        let on = i == cur;
        let (xx, yy) = (x - if on { 5.0 } else { 0.0 }, y + i as f32 * rh);
        let (x0, y0, x1, y1) = (v.x(xx), v.y(yy), v.x(xx + w + if on { 5.0 } else { 0.0 }), v.y(yy + rh - 1.5));
        art::round_rect(s, x0 + v.s(1.5), y0 + v.s(1.5), x1 - x0, y1 - y0, v.s(1.5), INK, 80);
        art::round_rect(s, x0, y0, x1 - x0, y1 - y0, v.s(1.5), INK, 255);
        let b = v.s(1.0);
        art::round_rect(s, x0 + b, y0 + b, x1 - x0 - 2 * b, y1 - y0 - 2 * b, v.s(1.0), if on { SEL } else { PAPER }, 255);
        let ink = if on { PAPER } else { INK };
        cmd_icon(s, v, i, xx + 8.0, yy + 6.2, ink);
        txt(s, v, xx + 16.0, yy + 1.8, 9.0, it, if on { PAPER } else { TEXT });
    }
}

/// Icone dei comandi a pennello: pennello (mossa), tre impronte (squadra), zaino, passi (via).
fn cmd_icon<S: Surface + ?Sized>(s: &mut S, v: V, i: usize, x: f32, y: f32, col: u32) {
    let k = v.k;
    let (cx, cy) = (v.x(x) as f32, v.y(y) as f32);
    let mut p = Path::new();
    match i {
        0 => {
            p.segment(cx - 3.5 * k, cy + 3.5 * k, cx + 1.5 * k, cy - 1.5 * k, 1.3 * k);
            p.polygon(&[(cx + 0.8 * k, cy - 2.6 * k), (cx + 4.0 * k, cy - 4.2 * k), (cx + 2.6 * k, cy - 0.8 * k)], false);
        }
        1 => {
            for (dx, dy) in [(-2.6f32, 1.6f32), (2.6, 1.6), (0.0, -2.4)] {
                p.ellipse(cx + dx * k, cy + dy * k, 1.6 * k, 1.6 * k, false);
            }
        }
        2 => {
            p.round_rect(cx - 3.4 * k, cy - 1.6 * k, 6.8 * k, 5.4 * k, 1.4 * k, false);
            p.segment(cx - 1.6 * k, cy - 1.8 * k, cx - 1.0 * k, cy - 3.8 * k, 0.9 * k);
            p.segment(cx + 1.6 * k, cy - 1.8 * k, cx + 1.0 * k, cy - 3.8 * k, 0.9 * k);
            p.segment(cx - 1.0 * k, cy - 3.8 * k, cx + 1.0 * k, cy - 3.8 * k, 0.9 * k);
        }
        _ => {
            p.ellipse(cx - 1.8 * k, cy + 1.6 * k, 1.3 * k, 2.0 * k, false);
            p.ellipse(cx + 1.8 * k, cy - 1.6 * k, 1.3 * k, 2.0 * k, false);
        }
    }
    p.fill(s, col, 255);
}

/// Elenco verticale con cursore.
fn list<S: Surface + ?Sized>(s: &mut S, v: V, x: f32, y: f32, lh: f32, items: &[String], cur: Option<usize>, size: f32) {
    for (i, it) in items.iter().enumerate() {
        let yy = y + i as f32 * lh;
        if cur == Some(i) {
            arrow(s, v, x - 8.0, yy + 1.0);
        }
        txt(s, v, x, yy, size, it, if cur == Some(i) { SEL } else { TEXT });
    }
}

/// Schermata della squadra: una riga per creatura con figura, nome, livello, PV.
#[allow(clippy::too_many_arguments)]
fn team_screen<S: Surface + ?Sized>(s: &mut S, g: &Play, v: V, team: &[Mon], cur: Option<usize>, active: Option<usize>, title: &str, w: i32, h: i32) {
    let p = &g.proj;
    // Pagina del quaderno: carta con le righe.
    s.fill_rect(0, 0, w, h, 0xEDE4CF);
    for y in (0..h).step_by(v.s(8.0).max(2) as usize) {
        s.fill_rect(0, y, w, v.s(1.0).max(1) / 2 + 1, 0xDDD2B8);
    }
    let rh = 21.0;
    for (i, m) in team.iter().enumerate().take(monster::TEAM) {
        let (col, row) = (i % 2, i / 2);
        let (x, y) = (6.0 + col as f32 * 116.0, 6.0 + row as f32 * (rh + 13.0));
        let on = cur == Some(i);
        let (x0, y0, x1, y1) = (v.x(x), v.y(y), v.x(x + 112.0), v.y(y + rh + 8.0));
        art::round_rect(s, x0, y0, x1 - x0, y1 - y0, v.s(5.0), if on { SEL } else { INK }, 255);
        let b = v.s(1.5);
        let bg = if !m.alive() {
            0xE8C0C0
        } else if active == Some(i) {
            0xD8F0FF
        } else {
            PAPER
        };
        art::round_rect(s, x0 + b, y0 + b, x1 - x0 - 2 * b, y1 - y0 - 2 * b, v.s(4.0), bg, 255);
        creature(s, p, &m.sp, v.x(x + 15.0), v.y(y + rh + 4.0), v.s(22.0), false, g.frame as f32 * 0.1 + i as f32);
        txt(s, v, x + 30.0, y + 3.0, 9.0, m.name(p), TEXT);
        let lv = format!("Lv{}", m.lv);
        txt(s, v, x + 86.0, y + 3.0, 8.0, &lv, TEXT);
        hp_bar(s, v, x + 30.0, y + 15.0, 56.0, m.hp, m.max_hp);
        let n = format!("{}/{}", m.hp, m.max_hp);
        txt(s, v, x + 30.0, y + 20.0, 7.0, &n, TEXT);
        status_tag(s, v, x + 88.0, y + 15.0, m.st);
    }
    boxy(s, v, 2.0, 132.0, 236.0, 26.0);
    txt(s, v, 10.0, 139.0, 10.0, title, TEXT);
}

// ---------------------------------------------------------------- menu da fermi e deposito

/// Disegna sopra il mondo il menu delle creature o il deposito (se aperti).
pub fn overlay<S: Surface + ?Sized>(s: &mut S, g: &Play, w: i32, h: i32) {
    let Mode::Mon(sc) = &g.mode else { return };
    let v = V::new(w, h);
    match &**sc {
        Screen::Field(f) => field(s, g, v, f, w, h),
        Screen::Depot(d) => depot(s, g, v, d),
        Screen::Duel(_) => {}
    }
}

fn note<S: Surface + ?Sized>(s: &mut S, v: V, t: &str) {
    if t.is_empty() {
        return;
    }
    boxy(s, v, 2.0, 132.0, 236.0, 26.0);
    txt(s, v, 10.0, 139.0, 10.0, t, TEXT);
}

fn field<S: Surface + ?Sized>(s: &mut S, g: &Play, v: V, f: &Field, w: i32, h: i32) {
    let p = &g.proj;
    let rows = monster::field_rows(g, f);
    match f.page {
        FPage::Main => {
            boxy(s, v, 150.0, 4.0, 86.0, 14.0 * rows.len() as f32 + 12.0);
            list(s, v, 162.0, 10.0, 14.0, &rows, Some(f.cur), 10.0);
            let gold = format!("Monete: {}", g.gold);
            boxy(s, v, 4.0, 4.0, 90.0, 20.0);
            txt(s, v, 10.0, 9.0, 9.0, &gold, TEXT);
            note(s, v, &f.note);
        }
        FPage::Team | FPage::Target => {
            let title = if f.page == FPage::Target { "Su chi lo usi?" } else { "Squadra: Ok per la scheda." };
            let cur = if f.page == FPage::Target { f.sel } else { f.cur };
            team_screen(s, g, v, &g.mons.team, Some(cur), None, if f.note.is_empty() { title } else { &f.note }, w, h);
        }
        FPage::Card => {
            if let Some(m) = g.mons.team.get(f.sel) {
                card_screen(s, g, v, m, w, h);
            }
            note(s, v, if f.note.is_empty() { "Ok: in testa alla squadra. Frecce: altra creatura." } else { &f.note });
        }
        FPage::Dex => dex(s, g, v, f.cur, w, h),
        FPage::Bag => {
            let n = rows.len().max(1) as f32;
            boxy(s, v, 110.0, 4.0, 126.0, 14.0 * n + 12.0);
            if rows.is_empty() {
                txt(s, v, 122.0, 10.0, 10.0, "Lo zaino è vuoto.", TEXT);
            }
            list(s, v, 122.0, 10.0, 14.0, &rows, Some(f.cur), 10.0);
            let desc = g.bag.get(f.cur).and_then(|(i, _)| p.item(i)).map(|it| it.desc.as_str()).unwrap_or("");
            note(s, v, if f.note.is_empty() { desc } else { &f.note });
        }
    }
}

/// Scheda: figura grande, elemento, statistiche e mosse.
fn card_screen<S: Surface + ?Sized>(s: &mut S, g: &Play, v: V, m: &Mon, w: i32, h: i32) {
    let p = &g.proj;
    s.fill_rect(0, 0, w, h, 0xF0E8D0);
    boxy(s, v, 4.0, 4.0, 92.0, 124.0);
    creature(s, p, &m.sp, v.x(50.0), v.y(86.0), v.s(64.0), false, g.frame as f32 * 0.1);
    let el = monster::element_of(p, &m.sp);
    element_tag(s, p, v, 10.0, 96.0, el);
    status_tag(s, v, 68.0, 96.0, m.st);
    let lv = format!("{}  Lv{}", m.name(p), m.lv);
    txt(s, v, 10.0, 10.0, 10.0, &lv, TEXT);
    let pe = format!("PE {}", m.xp);
    txt(s, v, 10.0, 112.0, 8.0, &pe, TEXT);
    boxy(s, v, 100.0, 4.0, 136.0, 124.0);
    let stats = [("PV", format!("{}/{}", m.hp, m.max_hp)), ("Attacco", format!("{}", m.atk)), ("Difesa", format!("{}", m.def)), ("Velocità", format!("{}", m.spd))];
    for (i, (a, b)) in stats.iter().enumerate() {
        let y = 10.0 + i as f32 * 12.0;
        txt(s, v, 108.0, y, 9.0, a, 0x606878);
        txt(s, v, 170.0, y, 9.0, b, TEXT);
    }
    for (i, (id, pp)) in m.moves.iter().enumerate() {
        let y = 62.0 + i as f32 * 15.0;
        let sk = p.skill(id);
        txt(s, v, 108.0, y, 9.0, sk.map(|k| k.name.as_str()).unwrap_or(id), TEXT);
        let n = format!("{pp}/{}", monster::max_pp(p, id));
        txt(s, v, 204.0, y, 8.0, &n, 0x606878);
        let c = sk.and_then(|k| p.element(&k.element)).map(|e| e.color).unwrap_or(0x9A9AA8);
        s.fill_rect(v.x(104.0), v.y(y + 1.0), v.s(2.0), v.s(8.0), c);
    }
}

/// Taccuino: elenco con visti e catturati, figura e descrizione della voce scelta.
fn dex<S: Surface + ?Sized>(s: &mut S, g: &Play, v: V, cur: usize, w: i32, h: i32) {
    let p = &g.proj;
    // Copertina del taccuino: inchiostro, con il sigillo vermiglio in basso.
    s.fill_rect(0, 0, w, h, 0x2A2533);
    art::round_rect(s, v.x(104.0), v.y(146.0), v.s(8.0), v.s(8.0), v.s(1.0), SEL, 255);
    let rows = monster::field_rows(g, &Field { page: FPage::Dex, ..Default::default() });
    boxy(s, v, 4.0, 4.0, 100.0, 152.0);
    let head = format!("Visti {}  Presi {}", g.mons.seen.len(), g.mons.caught.len());
    txt(s, v, 10.0, 8.0, 7.5, &head, 0x606878);
    let first = cur.saturating_sub(4).min(rows.len().saturating_sub(9));
    let shown: Vec<String> = rows.iter().skip(first).take(9).cloned().collect();
    list(s, v, 18.0, 22.0, 14.5, &shown, Some(cur - first), 9.0);
    boxy(s, v, 108.0, 4.0, 128.0, 152.0);
    let Some(c) = p.creatures.get(cur) else { return };
    if g.mons.seen.contains(&c.id) {
        creature(s, p, &c.id, v.x(172.0), v.y(78.0), v.s(56.0), false, g.frame as f32 * 0.1);
        txt(s, v, 116.0, 10.0, 10.0, &c.name, TEXT);
        element_tag(s, p, v, 116.0, 84.0, &c.element);
        let tag = if g.mons.caught.contains(&c.id) { "Catturato" } else { "Visto" };
        txt(s, v, 184.0, 85.0, 8.0, tag, 0x606878);
        for (i, l) in wrap(v, 8.0, &c.desc, 112.0).iter().take(5).enumerate() {
            txt(s, v, 116.0, 100.0 + i as f32 * 11.0, 8.0, l, TEXT);
        }
    } else {
        txt(s, v, 116.0, 10.0, 10.0, "???", TEXT);
        txt(s, v, 116.0, 100.0, 8.0, "Non l'hai ancora vista.", 0x606878);
    }
}

fn depot<S: Surface + ?Sized>(s: &mut S, g: &Play, v: V, d: &Depot) {
    let p = &g.proj;
    for (k, (title, list_)) in [("Squadra", &g.mons.team), ("Deposito", &g.mons.depot)].iter().enumerate() {
        let x = 4.0 + k as f32 * 118.0;
        boxy(s, v, x, 4.0, 114.0, 124.0);
        txt(s, v, x + 8.0, 8.0, 10.0, title, if (k == 1) == d.right { SEL } else { TEXT });
        let rows: Vec<String> = list_.iter().map(|m| format!("{} Lv{}", m.name(p), m.lv)).collect();
        let first = if (k == 1) == d.right { d.cur.saturating_sub(6) } else { 0 };
        let shown: Vec<String> = rows.iter().skip(first).take(7).cloned().collect();
        let cur = if (k == 1) == d.right { Some(d.cur - first) } else { None };
        list(s, v, x + 16.0, 24.0, 14.0, &shown, cur, 9.0);
    }
    note(s, v, if d.note.is_empty() { "Ok: sposta. Sinistra/Destra: colonna. Esc: esci." } else { &d.note });
}
