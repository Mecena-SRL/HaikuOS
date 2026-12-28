//! Host vettoriale (solo std). Ogni elemento è una forma analitica (segmento, cerchio,
//! rettangolo, triangolo) valutata con la distanza con bordo antialias: nessuna texture,
//! nessun bitmap, nitido a qualsiasi risoluzione (1920×1080, 800×480, ...).
//! Coordinate del tavolo: unità = px logici del core.

use alloc::string::ToString as _;
use alloc::vec::Vec;
#[cfg(target_os = "none")]
use crate::mate::Mate as _;
use pinball::{Pinball, State, BUMPERS, BUMPER_R, FP, KICKERS, SENSORS, TABLE_H, TABLE_W, WALLS};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Screen {
    Title,
    Play,
    Pause,
    Over,
    Scores,
}

/// Stato dell'interfaccia: schermata, voce scelta nel titolo, classifica (la più alta per prima).
#[derive(Clone, Copy)]
pub struct Ui {
    pub screen: Screen,
    pub sel: usize,
    pub top: [u32; 5],
}

impl Ui {
    pub fn new(screen: Screen) -> Self {
        Ui { screen, sel: 0, top: [0; 5] }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Next {
    Go(Screen),
    Quit,
    Stay,
}

/// Titolo: invio avvia. Pausa: `r` o invio riprende. Fine: `r` o invio ricomincia. `q` esce.
pub fn on_menu_key(s: Screen, key: &str) -> Next {
    match (s, key) {
        (Screen::Pause | Screen::Over, "q") => Next::Quit,
        (Screen::Pause | Screen::Over, "r" | "") => Next::Go(Screen::Play),
        _ => Next::Stay,
    }
}

type P = (f32, f32);
type Rgb = [f32; 3];

#[derive(Clone, Copy)]
enum Shape {
    Seg(P, P, f32),
    Circ(P, f32),
    /// centro, semilati, raggio d'angolo
    Rect(P, P, f32),
    /// convesso, antiorario (vedi `tri`)
    Tri([P; 3]),
}

#[derive(Clone, Copy)]
struct Prim {
    s: Shape,
    col: Rgb,
    a: f32,
}

fn p(s: Shape, col: Rgb) -> Prim {
    Prim { s, col, a: 1.0 }
}

fn tri(mut v: [P; 3]) -> Shape {
    let area = (v[1].0 - v[0].0) * (v[2].1 - v[0].1) - (v[1].1 - v[0].1) * (v[2].0 - v[0].0);
    if area < 0.0 {
        v.swap(1, 2);
    }
    Shape::Tri(v)
}

fn sub(a: P, b: P) -> P {
    (a.0 - b.0, a.1 - b.1)
}

fn dot(a: P, b: P) -> f32 {
    a.0 * b.0 + a.1 * b.1
}

/// Distanza con segno (negativa dentro), in unità del tavolo.
fn sdf(s: &Shape, q: P) -> f32 {
    match *s {
        Shape::Seg(a, b, r) => {
            let (pa, ba) = (sub(q, a), sub(b, a));
            let h = (dot(pa, ba) / dot(ba, ba)).clamp(0.0, 1.0);
            let d = sub(pa, (ba.0 * h, ba.1 * h));
            dot(d, d).sqrt() - r
        }
        Shape::Circ(c, r) => {
            let d = sub(q, c);
            dot(d, d).sqrt() - r
        }
        Shape::Rect(c, h, r) => {
            let d = sub(q, c);
            let (qx, qy) = (d.0.abs() - h.0 + r, d.1.abs() - h.1 + r);
            let (ox, oy) = (qx.max(0.0), qy.max(0.0));
            (ox * ox + oy * oy).sqrt() + qx.max(qy).min(0.0) - r
        }
        Shape::Tri(v) => {
            // massimo delle distanze dai lati uscenti: esatta dentro, approssimata fuori
            let mut d = f32::MIN;
            for i in 0..3 {
                let (a, b) = (v[i], v[(i + 1) % 3]);
                let e = sub(b, a);
                let l = dot(e, e).sqrt();
                d = d.max(dot(sub(q, a), (e.1 / l, -e.0 / l)));
            }
            d
        }
    }
}

fn bbox(s: &Shape) -> (P, P) {
    match *s {
        Shape::Seg(a, b, r) => ((a.0.min(b.0) - r, a.1.min(b.1) - r), (a.0.max(b.0) + r, a.1.max(b.1) + r)),
        Shape::Circ(c, r) => ((c.0 - r, c.1 - r), (c.0 + r, c.1 + r)),
        Shape::Rect(c, h, r) => ((c.0 - h.0 - r, c.1 - h.1 - r), (c.0 + h.0 + r, c.1 + h.1 + r)),
        Shape::Tri(v) => (
            (v[0].0.min(v[1].0).min(v[2].0), v[0].1.min(v[1].1).min(v[2].1)),
            (v[0].0.max(v[1].0).max(v[2].0), v[0].1.max(v[1].1).max(v[2].1)),
        ),
    }
}

/// Fotogramma RGB.
pub struct Frame {
    pub w: usize,
    pub h: usize,
    pub px: Vec<[u8; 3]>,
}

#[cfg(not(target_os = "none"))]
impl Frame {
    pub fn write_ppm(&self, out: &mut impl std::io::Write) -> std::io::Result<()> {
        write!(out, "P6\n{} {}\n255\n", self.w, self.h)?;
        for c in &self.px {
            out.write_all(c)?;
        }
        Ok(())
    }
}

/// Mappa tavolo→pixel: scala `s`, offset `ox`, `oy`.
#[derive(Clone, Copy)]
struct Map {
    s: f32,
    ox: f32,
    oy: f32,
}

/// Disegna le forme nel buffer; ognuna tocca solo il suo riquadro.
fn paint(buf: &mut [Rgb], w: usize, h: usize, m: Map, prims: &[Prim]) {
    for pr in prims {
        let (lo, hi) = bbox(&pr.s);
        let x0 = ((m.ox + lo.0 * m.s).floor() as isize - 1).clamp(0, w as isize - 1) as usize;
        let x1 = ((m.ox + hi.0 * m.s).ceil() as isize + 1).clamp(0, w as isize - 1) as usize;
        let y0 = ((m.oy + lo.1 * m.s).floor() as isize - 1).clamp(0, h as isize - 1) as usize;
        let y1 = ((m.oy + hi.1 * m.s).ceil() as isize + 1).clamp(0, h as isize - 1) as usize;
        for y in y0..=y1 {
            for x in x0..=x1 {
                let q = (((x as f32 + 0.5) - m.ox) / m.s, ((y as f32 + 0.5) - m.oy) / m.s);
                // cerchi: scarta gli angoli del riquadro senza radice quadrata
                if let Shape::Circ(c, r) = pr.s {
                    let d = sub(q, c);
                    if dot(d, d) > (r + 1.0) * (r + 1.0) {
                        continue;
                    }
                }
                let cov = (0.5 - sdf(&pr.s, q) * m.s).clamp(0.0, 1.0) * pr.a;
                if cov > 0.0 {
                    let c = &mut buf[y * w + x];
                    for k in 0..3 {
                        c[k] += (pr.col[k] - c[k]) * cov;
                    }
                }
            }
        }
    }
}

const WALL: Rgb = [0.36, 0.44, 0.66];
const KICK: Rgb = [0.45, 0.95, 1.0];
const FLIP_REST: Rgb = [0.80, 0.42, 0.14];
const FLIP_UP: Rgb = [1.0, 0.86, 0.38];
const BUMP: Rgb = [0.95, 0.22, 0.56];
const LIT: Rgb = [0.35, 1.0, 0.55];
const UNLIT: Rgb = [0.34, 0.44, 0.66];
const BALL: Rgb = [0.92, 0.95, 1.0];
const HUD: Rgb = [1.0, 0.95, 0.62];
const DARK: Rgb = [0.03, 0.04, 0.10];

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

/// Segmenti del display a sette segmenti (a b c d e f g = bit 0..6), per le cifre 0..9.
const DIGIT: [u8; 10] = [63, 6, 91, 79, 102, 109, 125, 7, 127, 111];

/// Numero a sette segmenti vettoriali. `hgt` in unità del tavolo; ritorna la larghezza.
fn digits(out: &mut Vec<Prim>, n: u32, x: f32, y: f32, hgt: f32, col: Rgb) -> f32 {
    let (w, m, t) = (hgt * 0.6, hgt * 0.5, hgt * 0.09);
    let gap = hgt * 0.35;
    let mut cx = x;
    for ch in n.to_string().bytes() {
        let mask = DIGIT[(ch - b'0') as usize];
        let at = |a: P| (cx + a.0, y + a.1);
        let segs: [(P, P); 7] = [
            ((0.0, 0.0), (w, 0.0)),
            ((w, 0.0), (w, m)),
            ((w, m), (w, hgt)),
            ((0.0, hgt), (w, hgt)),
            ((0.0, m), (0.0, hgt)),
            ((0.0, 0.0), (0.0, m)),
            ((0.0, m), (w, m)),
        ];
        for (k, (a, b)) in segs.iter().enumerate() {
            if mask & (1 << k) != 0 {
                out.push(p(Shape::Seg(at(*a), at(*b), t), col));
            }
        }
        cx += w + gap;
    }
    cx - x - gap
}

fn digits_width(n: u32, hgt: f32) -> f32 {
    let k = n.to_string().len() as f32;
    k * hgt * 0.6 + (k - 1.0) * hgt * 0.35
}

/// Tavolo: sempre disegnato.
/// Colori del mondo corrente: sfondo, aloni, pannello del tavolo.
fn world_palette(w: u8) -> (Rgb, Rgb, Rgb) {
    match w {
        0 => ([0.10, 0.25, 0.45], [0.35, 0.08, 0.30], DARK),
        1 => ([0.05, 0.25, 0.30], [0.10, 0.10, 0.35], [0.02, 0.06, 0.10]),
        _ => ([0.28, 0.12, 0.05], [0.10, 0.04, 0.12], [0.06, 0.03, 0.02]),
    }
}

/// Livello statico: sfondo, faro, tavolo, muri, paraurti. Cambia solo col mondo.
fn static_layer(world: u8, out: &mut Vec<Prim>) {
    let f = |v: f32| v / FP as f32;
    let (h1, h2, table_col) = world_palette(world);
    for (c, r, col, a) in [((80.0, 60.0), 150.0, h1, 0.35), ((120.0, 200.0), 120.0, h2, 0.30)] {
        out.push(Prim { s: Shape::Circ(c, r), col, a });
    }
    for k in 0..24u32 {
        let x = -60.0 + (k * 37 % 280) as f32;
        let y = -50.0 + (k * 53 % 340) as f32;
        out.push(Prim { s: Shape::Circ((x, y), 0.6 + (k % 3) as f32 * 0.3), col: [0.85, 0.9, 1.0], a: 0.5 });
    }
    // faro fuori dal tavolo, con la lampada e le onde
    out.push(p(Shape::Tri([(-27.0, 150.0), (-17.0, 150.0), (-19.0, 128.0)]), [0.25, 0.28, 0.38]));
    out.push(p(Shape::Rect((-22.0, 170.0), (4.0, 46.0), 1.0), [0.25, 0.28, 0.38]));
    out.push(Prim { s: Shape::Circ((-22.0, 124.0), 4.0), col: [1.0, 0.9, 0.5], a: 0.25 });
    out.push(p(Shape::Circ((-22.0, 124.0), 2.2), [1.0, 0.92, 0.6]));
    for k in 0..3u32 {
        let y = 222.0 + k as f32 * 6.0;
        out.push(Prim { s: Shape::Rect((80.0, y), (140.0, 1.2), 1.0), col: [0.20, 0.55, 0.65], a: 0.18 });
    }
    out.push(p(Shape::Rect((80.0, 120.0), (80.0, 120.0), 4.0), WALL));
    // bordo illuminato: la fascia esterna è più chiara, il campo resta scuro
    out.push(Prim { s: Shape::Rect((80.0, 120.0), (78.5, 118.5), 3.0), col: table_col, a: 1.0 });
    for w in WALLS {
        out.push(p(Shape::Seg((w[0] as f32, w[1] as f32), (w[2] as f32, w[3] as f32), 0.9), WALL));
    }
    for k in KICKERS {
        out.push(p(Shape::Seg((k[0] as f32, k[1] as f32), (k[2] as f32, k[3] as f32), 2.0), KICK));
    }
    for c in BUMPERS {
        let ctr = (c.0 as f32, c.1 as f32);
        let r = f(BUMPER_R as f32);
        out.push(Prim { s: Shape::Circ(ctr, r + 4.0), col: [1.0, 0.45, 0.72], a: 0.14 });
        out.push(p(Shape::Circ(ctr, r), BUMP));
        out.push(p(Shape::Circ(ctr, r - 2.4), DARK));
        out.push(p(Shape::Circ(ctr, 2.0), [1.0, 0.8, 0.9]));
    }
    for s in SENSORS.iter() {
        let ctr = (s.0 as f32, s.1 as f32);
        out.push(p(Shape::Circ(ctr, 3.0), UNLIT));
        out.push(p(Shape::Circ(ctr, 1.4), DARK));
    }
}

/// Livello dinamico: fascio del faro, sensori accesi, creature, flipper, palline.
fn dynamic_layer(g: &Pinball, out: &mut Vec<Prim>) {
    let f = |v: f32| v / FP as f32;
    let fp = |v: (i64, i64)| (f(v.0 as f32), f(v.1 as f32));
    // fascio del faro che ruota
    let ang = g.clock as f32 * 0.02;
    let tip = (-22.0 + ang.cos() * 60.0, 124.0 + ang.sin() * 60.0);
    out.push(Prim { s: Shape::Seg((-22.0, 124.0), tip, 1.2), col: [0.8, 0.9, 0.6], a: 0.10 });
    for (j, s) in SENSORS.iter().enumerate() {
        if g.lit & (1u8 << j) != 0 {
            out.push(p(Shape::Circ((s.0 as f32, s.1 as f32), 3.0), LIT));
            out.push(p(Shape::Circ((s.0 as f32, s.1 as f32), 1.4), DARK));
        }
    }
    let t = g.clock as f32 * 0.01;
    if g.world == 1 {
        // medusa nel mare aperto: scivola su una curva dolce
        let c = (80.0 + 50.0 * t.sin(), 150.0 + 14.0 * (t * 2.3).sin());
        out.push(Prim { s: Shape::Circ(c, 8.5), col: [0.5, 0.8, 1.0], a: 0.08 });
        out.push(Prim { s: Shape::Circ(c, 4.8), col: [0.7, 0.9, 1.0], a: 0.45 });
        out.push(Prim { s: Shape::Circ(c, 2.5), col: [0.9, 1.0, 1.0], a: 0.6 });
        for k in 0..4u32 {
            let x0 = c.0 - 3.0 + k as f32 * 2.0;
            let sway = (t * 3.0 + k as f32).sin() * 1.2;
            out.push(Prim { s: Shape::Seg((x0, c.1 + 3.0), (x0 + sway, c.1 + 12.0), 0.6), col: [0.7, 0.9, 1.0], a: 0.35 });
        }
    }
    if g.world == 0 {
        // granchio sul molo, fuori dal tavolo: cammina avanti e indietro
        let c = (-14.0 + 6.0 * (t * 2.0).sin(), 214.0);
        let pinch = 0.8 + 0.8 * (t * 6.0).sin().abs();
        out.push(p(Shape::Rect(c, (5.0, 2.5), 2.0), [0.85, 0.35, 0.25]));
        out.push(p(Shape::Circ((c.0 - 4.0, c.1 - 3.0), 1.0), [1.0, 1.0, 1.0]));
        out.push(p(Shape::Circ((c.0 + 4.0, c.1 - 3.0), 1.0), [1.0, 1.0, 1.0]));
        out.push(p(Shape::Circ((c.0 - 6.5, c.1 - 1.0), pinch), [0.85, 0.35, 0.25]));
        out.push(p(Shape::Circ((c.0 + 6.5, c.1 - 1.0), pinch), [0.85, 0.35, 0.25]));
        for k in 0..3u32 {
            let x = c.0 - 4.0 + k as f32 * 4.0;
            let step = (t * 8.0 + k as f32).sin() * 1.0;
            out.push(p(Shape::Seg((x, c.1 + 2.0), (x + step, c.1 + 5.0), 0.5), [0.85, 0.35, 0.25]));
            out.push(p(Shape::Seg((x, c.1 + 2.0), (x - step, c.1 + 5.0), 0.5), [0.85, 0.35, 0.25]));
        }
    }
    for fl in &g.flips {
        let (a, b) = (fp(fl.pivot), fp(fl.tip()));
        let up = (fl.dps.abs() as f32 / 20.0).min(1.0);
        out.push(Prim { s: Shape::Seg(a, b, 5.0), col: FLIP_UP, a: 0.12 + 0.12 * up });
        out.push(p(Shape::Seg(a, b, 2.8), mix(FLIP_REST, FLIP_UP, up)));
        out.push(p(Shape::Circ(a, 3.6), [0.2, 0.12, 0.05]));
        out.push(p(Shape::Circ(a, 1.4), FLIP_UP));
    }
    for b in g.balls.iter().filter(|b| b.live) {
        let c = fp(b.pos);
        let v = fp(b.vel);
        let sp = (v.0 * v.0 + v.1 * v.1).sqrt().max(1e-3);
        let u = (v.0 / sp, v.1 / sp);
        for k in 1..=4u32 {
            let kk = k as f32;
            let at = (c.0 - u.0 * kk * 1.6, c.1 - u.1 * kk * 1.6);
            out.push(Prim { s: Shape::Circ(at, 2.6 - kk * 0.4), col: [0.7, 0.9, 1.0], a: 0.30 - kk * 0.06 });
        }
        out.push(Prim { s: Shape::Circ(c, 4.2), col: [0.6, 0.8, 1.0], a: 0.15 });
        out.push(p(Shape::Circ(c, 3.0), BALL));
        out.push(p(Shape::Circ((c.0 - 0.9, c.1 - 0.9), 1.0), [1.0, 1.0, 1.0]));
    }
}

/// Lettere vettoriali (tratti in un riquadro 0..1) per il titolo LAMPLIGHT.
fn glyph(c: char) -> &'static [[f32; 4]] {
    match c {
        'L' => &[[0.0, 0.0, 0.0, 1.0], [0.0, 1.0, 0.7, 1.0]],
        'A' => &[[0.0, 1.0, 0.5, 0.0], [0.5, 0.0, 1.0, 1.0], [0.25, 0.6, 0.75, 0.6]],
        'M' => &[[0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 0.5, 0.6], [0.5, 0.6, 1.0, 0.0], [1.0, 0.0, 1.0, 1.0]],
        'P' => &[[0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [1.0, 0.0, 1.0, 0.5], [1.0, 0.5, 0.0, 0.5]],
        'I' => &[[0.5, 0.0, 0.5, 1.0]],
        'G' => &[[1.0, 0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0], [0.0, 1.0, 1.0, 1.0], [1.0, 1.0, 1.0, 0.5], [1.0, 0.5, 0.5, 0.5]],
        'H' => &[[0.0, 0.0, 0.0, 1.0], [1.0, 0.0, 1.0, 1.0], [0.0, 0.5, 1.0, 0.5]],
        'T' => &[[0.0, 0.0, 1.0, 0.0], [0.5, 0.0, 0.5, 1.0]],
        'O' => &[[0.0, 0.0, 1.0, 0.0], [1.0, 0.0, 1.0, 1.0], [1.0, 1.0, 0.0, 1.0], [0.0, 1.0, 0.0, 0.0]],
        'C' => &[[1.0, 0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0], [0.0, 1.0, 1.0, 1.0]],
        'E' => &[[1.0, 0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0], [0.0, 1.0, 1.0, 1.0], [0.0, 0.5, 0.7, 0.5]],
        'S' => &[[1.0, 0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 0.5], [0.0, 0.5, 1.0, 0.5], [1.0, 0.5, 1.0, 1.0], [1.0, 1.0, 0.0, 1.0]],
        'R' => &[[0.0, 0.0, 0.0, 1.0], [0.0, 0.0, 1.0, 0.0], [1.0, 0.0, 1.0, 0.5], [1.0, 0.5, 0.0, 0.5], [0.4, 0.5, 1.0, 1.0]],
        'F' => &[[0.0, 0.0, 0.0, 1.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.5, 0.7, 0.5]],
        _ => &[],
    }
}

/// Scrive `text` con tratti vettoriali, con alone morbido sotto.
fn word(out: &mut Vec<Prim>, text: &str, x0: f32, y0: f32, cell_h: f32, col: Rgb) {
    let (cw, gap) = (cell_h * 0.62, cell_h * 0.3);
    for (i, ch) in text.chars().enumerate() {
        let ox = x0 + i as f32 * (cw + gap);
        for st in glyph(ch) {
            let a = (ox + st[0] * cw, y0 + st[1] * cell_h);
            let b = (ox + st[2] * cw, y0 + st[3] * cell_h);
            out.push(Prim { s: Shape::Seg(a, b, cell_h * 0.16), col, a: 0.14 });
            out.push(p(Shape::Seg(a, b, cell_h * 0.05), col));
        }
    }
}

/// HUD in gioco: punteggio e vite in alto nel tavolo.
fn hud(g: &Pinball, out: &mut Vec<Prim>) {
    digits(out, g.score, 6.0, 5.0, 10.0, HUD);
    // missione: tre pallini, accesi man mano che la guardiana li richiede
    for i in 0..3u8 {
        out.push(p(Shape::Circ((6.0 + i as f32 * 6.0, 27.0), 2.0), if i < g.mission { HUD } else { UNLIT }));
    }
    // moltiplicatore: quattro pallini, accesi fino al livello attuale
    for i in 0..4u32 {
        let on = i + 1 < g.mult;
        out.push(p(Shape::Circ((6.0 + i as f32 * 6.0, 20.0), 2.0), if on { LIT } else { UNLIT }));
    }
    // carica della leva nella corsia, solo in attesa di lancio
    if g.state == State::Ready {
        let h = g.charge as f32 * 1.8;
        out.push(p(Shape::Rect((149.0, 232.0 - h / 2.0), (1.2, h / 2.0), 1.0), mix(LIT, HUD, g.charge as f32 / 100.0)));
    }
    for i in 0..3u8 {
        let on = i < g.lives;
        out.push(p(Shape::Circ((150.0 - i as f32 * 8.0, 10.0), 2.5), if on { BALL } else { UNLIT }));
    }
}

/// Pannello di menu centrato nel tavolo, con il contenuto della schermata.
fn overlay(g: &Pinball, ui: &Ui, out: &mut Vec<Prim>) {
    let c = (80.0, 120.0);
    let s = ui.screen;
    out.push(p(Shape::Rect(c, (62.0, 48.0), 5.0), [0.9, 0.55, 0.2]));
    out.push(p(Shape::Rect(c, (60.0, 46.0), 4.0), [0.04, 0.05, 0.12]));
    match s {
        Screen::Title => {
            let x = 80.0 - word_width("LAMPLIGHT", 14.0) / 2.0;
            word(out, "LAMPLIGHT", x, 30.0, 14.0, FLIP_UP);
            // tre voci a icona: gioca, classifica, esci
            for i in 0..3usize {
                let y = 96.0 + i as f32 * 14.0;
                let on = i == ui.sel;
                out.push(p(Shape::Rect((61.0, y), (31.0, 5.5), 2.5), if on { FLIP_UP } else { [0.22, 0.28, 0.48] }));
                let ink = if on { DARK } else { [0.82, 0.88, 1.0] };
                match i {
                    0 => out.push(p(tri([(52.0, y - 3.0), (52.0, y + 3.0), (58.0, y)]), ink)),
                    1 => {
                        out.push(p(Shape::Rect((50.0, y + 1.5), (1.2, 1.5), 0.3), ink));
                        out.push(p(Shape::Rect((55.0, y), (1.2, 3.0), 0.3), ink));
                        out.push(p(Shape::Rect((60.0, y - 1.5), (1.2, 4.5), 0.3), ink));
                    }
                    _ => {
                        out.push(p(Shape::Seg((48.0, y - 3.0), (58.0, y + 3.0), 0.8), ink));
                        out.push(p(Shape::Seg((58.0, y - 3.0), (48.0, y + 3.0), 0.8), ink));
                    }
                }
            }
            // la guardiana Mabel: cappello, testa e corpo
            out.push(p(Shape::Rect((121.0, 113.0), (7.0, 8.0), 2.0), [0.34, 0.44, 0.74]));
            out.push(p(Shape::Circ((121.0, 100.0), 4.5), [0.95, 0.8, 0.65]));
            out.push(p(tri([(111.0, 96.0), (131.0, 96.0), (121.0, 86.0)]), [0.7, 0.2, 0.25]));
            let breath = 0.06 + 0.06 * (g.clock as f32 * 0.05).sin().abs();
            out.push(Prim { s: Shape::Circ((121.0, 100.0), 9.0), col: [1.0, 0.85, 0.5], a: breath });
        }
        Screen::Scores => {
            // titolo a barra e cinque righe: binario sempre visibile, barra in proporzione al primo
            let word_w = word_width("CLASSIFICA", 6.0);
            word(out, "CLASSIFICA", 73.0 - word_w / 2.0, 80.0, 6.0, KICK);
            let top = ui.top[0].max(1) as f32;
            for (i, sc) in ui.top.iter().enumerate() {
                let y = 98.0 + i as f32 * 11.0;
                let col = mix(UNLIT, HUD, 1.0 - i as f32 * 0.18);
                digits(out, i as u32 + 1, 27.0, y - 3.0, 6.0, col);
                out.push(p(Shape::Rect((73.0, y), (37.0, 3.0), 1.5), [0.10, 0.14, 0.26]));
                let len = (*sc as f32 / top) * 70.0;
                if *sc > 0 {
                    out.push(p(Shape::Rect((37.0 + len / 2.0, y), (len / 2.0, 2.2), 1.2), col));
                    digits(out, *sc, 39.0 + len, y - 3.0, 6.0, col);
                }
            }
        }
        Screen::Pause => {
            out.push(p(Shape::Rect((74.0, 110.0), (3.0, 11.0), 1.0), FLIP_UP));
            out.push(p(Shape::Rect((86.0, 110.0), (3.0, 11.0), 1.0), FLIP_UP));
            out.push(p(Shape::Rect((80.0, 132.0), (36.0, 1.5), 1.5), KICK));
        }
        Screen::Over => {
            let w = digits_width(g.score, 12.0);
            digits(out, g.score, c.0 - w / 2.0, 96.0, 12.0, HUD);
            // etichetta del record: barra accesa se il punteggio lo eguaglia
            let record = g.score >= g.high && g.score > 0;
            out.push(p(Shape::Rect((c.0, 113.0), (18.0, 1.0), 1.0), if record { LIT } else { UNLIT }));
            let w = digits_width(g.high, 6.0);
            digits(out, g.high, c.0 - w / 2.0, 116.0, 6.0, if record { LIT } else { UNLIT });
            out.push(p(Shape::Rect((80.0, 132.0), (36.0, 1.5), 1.5), KICK));
        }
        Screen::Play => {}
    }
}

/// Renderer con cache: il livello statico si ridisegna solo al cambio di risoluzione o di mondo.
pub struct Renderer {
    key: (usize, usize, u8),
    base: Vec<Rgb>,
    buf: Vec<Rgb>,
}

impl Renderer {
    pub fn new() -> Self {
        Renderer { key: (0, 0, 0), base: Vec::new(), buf: Vec::new() }
    }

    /// Fotogramma `w`×`h`, qualsiasi risoluzione. Il tavolo è centrato in proporzione, con bordi neri.
    pub fn frame(&mut self, g: &Pinball, ui: &Ui, w: usize, h: usize) -> Frame {
        let screen = ui.screen;
        let s = (w as f32 / TABLE_W as f32).min(h as f32 / TABLE_H as f32);
        let m = Map {
            s,
            ox: (w as f32 - TABLE_W as f32 * s) / 2.0,
            oy: (h as f32 - TABLE_H as f32 * s) / 2.0,
        };
        if self.key != (w, h, g.world) {
            self.base.clear();
            self.base.resize(w * h, [0.0; 3]);
            for y in 0..h {
                let row = mix([0.02, 0.03, 0.08], [0.07, 0.09, 0.20], y as f32 / h as f32);
                self.base[y * w..(y + 1) * w].fill(row);
            }
            let mut st = Vec::with_capacity(96);
            static_layer(g.world, &mut st);
            paint(&mut self.base, w, h, m, &st);
            self.key = (w, h, g.world);
        }
        self.buf.clear();
        self.buf.extend_from_slice(&self.base);
        let mut dy = Vec::with_capacity(96);
        dynamic_layer(g, &mut dy);
        if matches!(screen, Screen::Play | Screen::Pause | Screen::Over) {
            hud(g, &mut dy);
        }
        paint(&mut self.buf, w, h, m, &dy);
        if screen != Screen::Play {
            for c in self.buf.iter_mut() {
                *c = mix(*c, [0.03, 0.04, 0.10], 0.65);
            }
            let mut ov = Vec::with_capacity(48);
            overlay(g, ui, &mut ov);
            paint(&mut self.buf, w, h, m, &ov);
        }
        let px = self
            .buf
            .iter()
            .map(|c| [(c[0] * 255.0 + 0.5) as u8, (c[1] * 255.0 + 0.5) as u8, (c[2] * 255.0 + 0.5) as u8])
            .collect();
        Frame { w, h, px }
    }
}

/// Fotogramma singolo, senza cache (per gli screenshot).
pub fn render(g: &Pinball, ui: &Ui, w: usize, h: usize) -> Frame {
    Renderer::new().frame(g, ui, w, h)
}

fn word_width(text: &str, cell_h: f32) -> f32 {
    let n = text.chars().count() as f32;
    n * cell_h * 0.62 + (n - 1.0) * cell_h * 0.3
}

/// Testo dei menu per il terminale.
#[cfg(not(target_os = "none"))]
pub fn menu_text(ui: &Ui, g: &Pinball) {
    match ui.screen {
        Screen::Title => {
            let voci = ["GIOCA", "CLASSIFICA", "ESCI"];
            println!("LAMPLIGHT. w su, s giù, invio scegli:");
            for (i, v) in voci.iter().enumerate() {
                println!("{} {}", if i == ui.sel { ">" } else { " " }, v);
            }
        }
        Screen::Scores => {
            println!("CLASSIFICA");
            for (i, sc) in ui.top.iter().enumerate() {
                println!("{}. {}", i + 1, sc);
            }
            println!("un tasto per tornare");
        }
        Screen::Pause => println!("PAUSA: r riprendi, q esci"),
        Screen::Over => println!("FINE: punti {}  record {}. invio ricomincia, m menu, q esci", g.score, g.high),
        Screen::Play => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pausa_e_fine_tasti() {
        assert_eq!(on_menu_key(Screen::Pause, "r"), Next::Go(Screen::Play));
        assert_eq!(on_menu_key(Screen::Pause, "x"), Next::Stay);
        assert_eq!(on_menu_key(Screen::Over, ""), Next::Go(Screen::Play));
        assert_eq!(on_menu_key(Screen::Pause, "q"), Next::Quit);
    }

    #[test]
    fn fotogramma_a_ogni_risoluzione() {
        for (w, h) in [(320, 480), (800, 480), (1920, 1080)] {
            let f = render(&Pinball::new(), &Ui::new(Screen::Play), w, h);
            assert_eq!((f.w, f.h, f.px.len()), (w, h, w * h));
        }
    }

    #[test]
    fn fine_mostra_punteggio() {
        let mut g = Pinball::new();
        g.score = 1234;
        let a = render(&g, &Ui::new(Screen::Over), 160, 240);
        let b = render(&Pinball::new(), &Ui::new(Screen::Over), 160, 240);
        assert_ne!(a.px, b.px);
    }
}

#[cfg(test)]
mod bench {
    use super::*;

    /// `cargo test --release -- --ignored --nocapture bench`
    #[test]
    #[ignore]
    fn bench_frame() {
        let g = Pinball::new();
        let ui = Ui::new(Screen::Play);
        let t = std::time::Instant::now();
        let mut r = Renderer::new();
        for _ in 0..50 {
            std::hint::black_box(r.frame(&g, &ui, 800, 480));
        }
        println!("BENCH pinball 800x480 (cache) {:.1} us/frame", t.elapsed().as_secs_f64() * 1e6 / 50.0);
    }
}
