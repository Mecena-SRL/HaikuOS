//! Disegno della corsa: suolo in Mode 7 dietro al kart del giocatore (telecamera che insegue),
//! cielo per pista (giorno, tramonto, notte) con sagome in parallasse, kart e oggetti come
//! sprite vettoriali in scala, interfaccia (giro, posizione, tempo, oggetto, minimappa),
//! conto alla rovescia, ordine d'arrivo e classifica della coppa. Legge `Race`, non lo cambia.

use crate::art::{self, Cam7};
use crate::play::Play;
use crate::race::{time_text, Car, Phase, Power, Race, Sky, COUNT, POINTS};
use alloc::format;
use alloc::vec::Vec;
use core::f32::consts::TAU;
use haiku_engine::raster::{cos, mix, sin, Path, Surface};

const INK: u32 = 0xF4F6FA;
const GOLD: u32 = 0xF2C230;
const SILVER: u32 = 0xC9D2DE;
const BRONZE: u32 = 0xD08A4A;

/// Telecamera: dietro e sopra il kart del giocatore, verso inseguito con ritardo.
pub fn camera(r: &Race, h: i32) -> Cam7 {
    let c = &r.cars[0];
    Cam7 { x: c.x, y: c.y, angle: r.cam, height: 1.2, horizon: h * 2 / 5, fov: 1.2 }
}

/// Disegna il fotogramma della corsa.
pub fn draw<S: Surface>(s: &mut S, g: &Play, r: &Race, w: i32, h: i32) {
    scene(s, g, r, w, h);
    match r.phase {
        Phase::Results => results(s, g, r, w, h),
        Phase::Standings | Phase::Done => standings(s, g, r, w, h),
        _ => hud(s, g, r, w, h),
    }
}

// ---------------------------------------------------------------- scena

fn scene<S: Surface>(s: &mut S, g: &Play, r: &Race, w: i32, h: i32) {
    let p = &g.proj;
    let m = &p.maps[r.map];
    let cam = camera(r, h);
    art::mode7(s, p, m, &cam, r.frame);
    if r.sky != Sky::Giorno {
        sky(s, r, &cam, w);
    }
    art::mode7_billboards(s, p, m, &cam, r.frame);
    // Sprite: kart, scatole, olio, razzi; dal più lontano.
    let mut list: Vec<(f32, i32, i32, u8, usize)> = Vec::with_capacity(r.cars.len() + r.boxes.len() + r.objs.len());
    let mut put = |x: f32, y: f32, kind: u8, i: usize| {
        if let Some((sx, sy, k)) = art::project(&cam, w, h, x, y) {
            if k > 2.0 && sx > -(k as i32) * 2 && sx < w + k as i32 * 2 && sy > cam.horizon - 2 && sy < h + k as i32 * 2 {
                list.push((k, sx, sy, kind, i));
            }
        }
    };
    for (i, c) in r.cars.iter().enumerate() {
        put(c.x, c.y, 0, i);
    }
    for (i, b) in r.boxes.iter().enumerate() {
        if b.2 == 0 {
            put(b.0 as f32 + 0.5, b.1 as f32 + 0.5, 1, i);
        }
    }
    for (i, o) in r.objs.iter().enumerate() {
        put(o.x, o.y, 2, i);
    }
    list.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(core::cmp::Ordering::Equal));
    for (k, x, y, kind, i) in list {
        let (x, y) = (x as f32, y as f32);
        match kind {
            0 => {
                let c = &r.cars[i];
                let kd = &p.race.karts[c.kart];
                let (_, cols) = art::resolve_look(p, &kd.look);
                let body = if kd.color != 0 { kd.color } else { cols[0] };
                kart(s, c, cam.angle, x, y, k, [body, cols[1], cols[0], cols[2]], r.frame + i as u32 * 7);
            }
            1 => item_box(s, x, y, k, r.frame),
            _ => {
                let o = &r.objs[i];
                if o.rocket {
                    rocket(s, x, y, k, r.frame);
                } else {
                    oil(s, x, y, k);
                }
            }
        }
    }
}

/// Riempie un poligono.
fn poly<S: Surface>(s: &mut S, pts: &[(f32, f32)], rgb: u32, a: u8) {
    let mut p = Path::new();
    p.polygon(pts, false);
    p.fill(s, rgb, a);
}

fn ell<S: Surface>(s: &mut S, x: f32, y: f32, rx: f32, ry: f32, rgb: u32, a: u8) {
    let mut p = Path::new();
    p.ellipse(x, y, rx.max(0.5), ry.max(0.5), false);
    p.fill(s, rgb, a);
}

const fn dk(c: u32, t: u32) -> u32 {
    art::dk(c, t)
}

const fn lt(c: u32, t: u32) -> u32 {
    art::lt(c, t)
}

/// Kart in finto 3D: telaio estruso, quattro ruote, pilota con casco; ombra, turbo, scintille
/// della derapata, scudo. (x, y) = punto a terra sullo schermo, `k` = pixel per tile.
/// `col` = carrozzeria, casco, tuta, pelle.
fn kart<S: Surface>(s: &mut S, c: &Car, cam: f32, x: f32, y: f32, k: f32, col: [u32; 4], frame: u32) {
    if c.fall > 40 {
        // Appena caduto: spruzzi.
        for j in 0..5 {
            let a = j as f32 * 1.3 + frame as f32 * 0.2;
            ell(s, x + cos(a) * k * 0.35, y - k * (0.1 + 0.25 * ((frame + j * 3) % 8) as f32 / 8.0), k * 0.06, k * 0.06, 0xE8F4FF, 200);
        }
        return;
    }
    let rel = c.ang - cam;
    let (cr, sr) = (cos(rel), sin(rel));
    let lift = c.z.max(0.0) * k;
    let sink = if c.fall > 0 { (40 - c.fall) as f32 / 40.0 } else { 0.0 };
    let k = k * (1.0 - sink * 0.6);
    // Punto del kart (destra, avanti, su) in tile → schermo.
    let pr = |lx: f32, ly: f32, lz: f32| -> (f32, f32, f32) {
        let depth = -lx * sr + ly * cr;
        (x + (lx * cr + ly * sr) * k, y - lift - lz * k - depth * k * 0.32, depth)
    };
    // Ombra.
    ell(s, x, y, k * 0.42, k * 0.16, 0x000000, if c.z > 0.0 { 70 } else { 110 });
    let (hw, hl) = (0.27, 0.4);
    // Ruote dietro al telaio (le più lontane prima).
    let wheels = [(-0.3, 0.26), (0.3, 0.26), (-0.3, -0.27), (0.3, -0.27)];
    let mut order = [0usize, 1, 2, 3];
    order.sort_by(|&a, &b| {
        let da = pr(wheels[a].0, wheels[a].1, 0.0).2;
        let db = pr(wheels[b].0, wheels[b].1, 0.0).2;
        db.partial_cmp(&da).unwrap_or(core::cmp::Ordering::Equal)
    });
    let wheel = |s: &mut S, i: usize| {
        let (wx, wy, _) = pr(wheels[i].0, wheels[i].1, 0.11);
        let rx = k * (0.07 + 0.06 * sr.abs());
        ell(s, wx, wy, rx, k * 0.12, 0x1A1A20, 255);
        ell(s, wx, wy, rx * 0.45, k * 0.05, 0x8A8F9C, 255);
    };
    for &i in &order[..2] {
        wheel(s, i);
    }
    // Telaio: fondo e lati visibili, poi il piano.
    let corners = [(-hw, hl * 0.8), (hw, hl * 0.8), (hw + 0.04, -hl), (-hw - 0.04, -hl)];
    let lo: Vec<(f32, f32, f32)> = corners.iter().map(|&(a, b)| pr(a, b, 0.08)).collect();
    let hi: Vec<(f32, f32, f32)> = corners.iter().map(|&(a, b)| pr(a, b, 0.22)).collect();
    let mut faces = [0usize, 1, 2, 3];
    faces.sort_by(|&a, &b| {
        let da = lo[a].2 + lo[(a + 1) % 4].2;
        let db = lo[b].2 + lo[(b + 1) % 4].2;
        db.partial_cmp(&da).unwrap_or(core::cmp::Ordering::Equal)
    });
    for &f in &faces {
        let n = (f + 1) % 4;
        let q = [(lo[f].0, lo[f].1), (lo[n].0, lo[n].1), (hi[n].0, hi[n].1), (hi[f].0, hi[f].1)];
        poly(s, &q, dk(col[0], if f == 2 { 20 } else { 55 }), 255);
    }
    let top: Vec<(f32, f32)> = hi.iter().map(|p| (p.0, p.1)).collect();
    poly(s, &top, col[0], 255);
    // Muso e alettone.
    let (n0, n1) = (pr(-0.14, hl + 0.08, 0.16), pr(0.14, hl + 0.08, 0.16));
    let (n2, n3) = (pr(0.18, hl * 0.6, 0.24), pr(-0.18, hl * 0.6, 0.24));
    poly(s, &[(n0.0, n0.1), (n1.0, n1.1), (n2.0, n2.1), (n3.0, n3.1)], lt(col[0], 30), 255);
    let (a0, a1) = (pr(-0.3, -hl, 0.36), pr(0.3, -hl, 0.36));
    let (b0, b1) = (pr(0.3, -hl + 0.06, 0.3), pr(-0.3, -hl + 0.06, 0.3));
    poly(s, &[(a0.0, a0.1), (a1.0, a1.1), (b0.0, b0.1), (b1.0, b1.1)], dk(col[0], 70), 255);
    // Pilota: tuta e casco con visiera.
    let (bx, by, _) = pr(0.0, -0.08, 0.36);
    ell(s, bx, by, k * 0.16, k * 0.14, col[2], 255);
    let (hx, hy, _) = pr(0.0, -0.06, 0.55);
    ell(s, hx, hy, k * 0.13, k * 0.13, col[1], 255);
    ell(s, hx - k * 0.03, hy - k * 0.05, k * 0.04, k * 0.03, 0xFFFFFF, 150);
    if cr > -0.2 {
        // Visiera verso la telecamera solo di fronte; da dietro una striscia.
        let (vx, vy, _) = pr(0.0, 0.07, 0.55);
        if cr < 0.3 {
            ell(s, vx, vy, k * 0.08, k * 0.04, 0x202838, 255);
        } else {
            ell(s, hx, hy - k * 0.02, k * 0.1, k * 0.025, dk(col[1], 60), 255);
        }
    } else {
        let (vx, vy, _) = pr(0.0, 0.08, 0.55);
        ell(s, vx, vy, k * 0.1, k * 0.05, 0x202838, 255);
        let (fx, fy, _) = pr(0.0, 0.1, 0.5);
        ell(s, fx, fy + k * 0.04, k * 0.05, k * 0.025, col[3], 255);
    }
    for &i in &order[2..] {
        wheel(s, i);
    }
    // Turbo: fiamma dallo scarico.
    if c.boost > 0 {
        let (ex, ey, _) = pr(0.0, -hl - 0.12, 0.16);
        let fl = 0.7 + 0.3 * ((frame % 4) as f32 / 3.0);
        ell(s, ex, ey, k * 0.12 * fl, k * 0.09 * fl, 0xFF7A1A, 230);
        ell(s, ex, ey, k * 0.06 * fl, k * 0.05 * fl, 0xFFF2A0, 255);
    }
    // Derapata: scintille alle ruote dietro, colore secondo la carica.
    if c.drift != 0 {
        let sc = if c.charge > 110 {
            0xFF8A2A
        } else if c.charge > 50 {
            0x5AB4FF
        } else {
            0xFFE070
        };
        for i in 2..4 {
            let (wx, wy, _) = pr(wheels[i].0, wheels[i].1 - 0.1, 0.02);
            for j in 0..3 {
                let a = (frame + j * 5) as f32 * 0.9 + i as f32;
                ell(s, wx + cos(a) * k * 0.08, wy - (j as f32) * k * 0.04, k * 0.03, k * 0.03, sc, 230);
            }
        }
    }
    if c.shield > 0 {
        let a = if c.shield < 120 && frame % 8 < 4 { 40 } else { 80 };
        ell(s, x, y - lift - k * 0.3, k * 0.55, k * 0.45, 0x7FE8FF, a);
        let mut p = Path::new();
        p.ellipse(x, y - lift - k * 0.3, k * 0.55, k * 0.45, false);
        let mut o = Path::new();
        p.stroke_into(&mut o, (k * 0.03).max(1.0));
        o.fill(s, 0xCFF8FF, 200);
    }
    if c.spin > 0 {
        for j in 0..3 {
            let a = frame as f32 * 0.3 + j as f32 * TAU / 3.0;
            ell(s, x + cos(a) * k * 0.3, y - lift - k * 0.75 + sin(a) * k * 0.08, k * 0.05, k * 0.05, 0xFFE070, 255);
        }
    }
}

/// Scatola degli oggetti: cubo che gira sospeso, con il punto di domanda.
fn item_box<S: Surface>(s: &mut S, x: f32, y: f32, k: f32, frame: u32) {
    ell(s, x, y, k * 0.25, k * 0.08, 0x000000, 80);
    let cy = y - k * (0.45 + 0.05 * sin(frame as f32 * 0.08));
    let a = frame as f32 * 0.05;
    let r = k * 0.26;
    let pts: Vec<(f32, f32)> = (0..4).map(|i| {
        let t = a + i as f32 * TAU / 4.0;
        (x + cos(t) * r * 1.2, cy + sin(t) * r * 0.5)
    }).collect();
    let hue = [0xFF5A7A, 0xFFC93C, 0x5AD08A, 0x5AB4FF][(frame / 20 % 4) as usize];
    // Facce: corpo, poi il coperchio in alto.
    let mut body = Path::new();
    body.round_rect(x - r, cy - r * 0.7, r * 2.0, r * 1.7, r * 0.25, false);
    body.fill(s, hue, 200);
    let top: Vec<(f32, f32)> = pts.iter().map(|&(px, py)| (px, py - r * 0.7)).collect();
    poly(s, &top, lt(hue, 50), 230);
    let size = (r * 1.2) as i32;
    if size >= 6 {
        let tw = art::text_w(size, "?");
        art::text(s, x as i32 - tw / 2, (cy - r * 0.35) as i32, size, "?", 0xFFFFFF);
    }
}

fn oil<S: Surface>(s: &mut S, x: f32, y: f32, k: f32) {
    ell(s, x, y, k * 0.42, k * 0.14, 0x14121A, 230);
    ell(s, x - k * 0.12, y - k * 0.02, k * 0.13, k * 0.04, 0x6A5AC8, 150);
    ell(s, x + k * 0.1, y + k * 0.03, k * 0.08, k * 0.025, 0x5AB4C8, 130);
}

fn rocket<S: Surface>(s: &mut S, x: f32, y: f32, k: f32, frame: u32) {
    let cy = y - k * 0.3;
    ell(s, x, y, k * 0.2, k * 0.06, 0x000000, 90);
    ell(s, x, cy, k * 0.16, k * 0.16, 0xD83A3A, 255);
    ell(s, x, cy, k * 0.1, k * 0.1, 0xF2F2F2, 255);
    ell(s, x, cy, k * 0.05, k * 0.05, 0xD83A3A, 255);
    let f = 0.7 + 0.3 * ((frame % 3) as f32 / 2.0);
    ell(s, x, cy + k * 0.2, k * 0.07 * f, k * 0.1 * f, 0xFFB03A, 220);
}

// ---------------------------------------------------------------- cielo

/// Cielo di tramonto o di notte sopra l'orizzonte, con sagome in parallasse.
fn sky<S: Surface>(s: &mut S, r: &Race, cam: &Cam7, w: i32) {
    let hz = cam.horizon;
    let (top, low) = match r.sky {
        Sky::Notte => (0x070A22, 0x4A4E86),
        _ => (0x2A1446, 0xFF9A4A),
    };
    for y in 0..hz {
        s.fill_rect(0, y, w, 1, mix(top, low, (y * y * 255 / (hz * hz).max(1)) as u32));
    }
    let focal = w as f32 * 0.5 * cos(cam.fov * 0.5) / sin(cam.fov * 0.5);
    let sx = |az: f32| -> f32 { w as f32 * 0.5 + crate::race::wrap(az - cam.angle) * focal };
    let hzf = hz as f32;
    let u = hzf / 100.0;
    match r.sky {
        Sky::Notte => {
            // Stelle e luna lontanissime, poi la città.
            for i in 0..60u32 {
                let hsh = i.wrapping_mul(2_654_435_761);
                let az = (hsh % 6283) as f32 / 1000.0;
                let x = sx(az);
                if x < 0.0 || x > w as f32 {
                    continue;
                }
                let yy = (hsh >> 13) % 70;
                let tw = if (r.frame / 20 + i) % 9 == 0 { 120 } else { 230 };
                s.blend(x as i32, (yy as f32 * u) as i32, 0xFFFFFF, tw);
            }
            let mx = sx(2.2);
            ell(s, mx, hzf * 0.25, u * 9.0, u * 9.0, 0xF4F0D8, 255);
            ell(s, mx + u * 3.0, hzf * 0.25 - u * 2.0, u * 7.5, u * 7.5, top, 255);
            skyline(s, &sx, w, hzf, u, 0x1A1C3A, 0.6, 7, r.frame);
            skyline(s, &sx, w, hzf, u, 0x0E1024, 1.0, 13, r.frame);
        }
        _ => {
            // Vulcani in lontananza con colate e fumo.
            let mut p = Path::new();
            for i in 0..9 {
                let az = i as f32 * TAU / 9.0 + 0.3;
                let x = sx(az);
                let hh = u * (22.0 + ((i * 37) % 5) as f32 * 7.0);
                let bw = hh * 1.6;
                if x + bw < 0.0 || x - bw > w as f32 {
                    continue;
                }
                p.polygon(&[(x - bw, hzf + 1.0), (x - bw * 0.18, hzf - hh), (x + bw * 0.18, hzf - hh), (x + bw, hzf + 1.0)], false);
            }
            p.fill(s, 0x3A1424, 255);
            for i in 0..9 {
                let az = i as f32 * TAU / 9.0 + 0.3;
                let x = sx(az);
                let hh = u * (22.0 + ((i * 37) % 5) as f32 * 7.0);
                if x < -40.0 * u || x > w as f32 + 40.0 * u {
                    continue;
                }
                poly(s, &[(x - hh * 0.16, hzf - hh), (x + hh * 0.16, hzf - hh), (x + hh * 0.05, hzf - hh * 0.55), (x - hh * 0.08, hzf - hh * 0.6)], 0xFF6A1A, 230);
                for j in 0..3 {
                    let t = ((r.frame / 3 + j * 40 + i * 13) % 120) as f32 / 120.0;
                    ell(s, x + t * u * 10.0, hzf - hh - t * u * 30.0, u * (3.0 + t * 6.0), u * (2.0 + t * 4.0), 0x4A3040, (160.0 * (1.0 - t)) as u8);
                }
            }
        }
    }
}

/// Palazzi della città notturna attorno all'orizzonte, con finestre accese.
#[allow(clippy::too_many_arguments)]
fn skyline<S: Surface>(s: &mut S, sx: &dyn Fn(f32) -> f32, w: i32, hz: f32, u: f32, col: u32, depth: f32, seed: u32, frame: u32) {
    let n = 40;
    let step = TAU / n as f32;
    let mut p = Path::new();
    let mut lights: Vec<(f32, f32)> = Vec::new();
    for i in 0..n {
        let x0 = sx(i as f32 * step);
        let x1 = x0 + step * w as f32 * 0.5 / 0.6;
        if x1 < 0.0 || x0 > w as f32 || x1 < x0 {
            continue;
        }
        let hsh = (i as u32 + seed).wrapping_mul(2_246_822_519) >> 7;
        let hh = u * (8.0 + (hsh % 28) as f32) * depth;
        p.polygon(&[(x0, hz + 1.0), (x0, hz - hh), (x1 - 1.0, hz - hh), (x1 - 1.0, hz + 1.0)], false);
        if depth >= 1.0 {
            let (cols, rows) = (((x1 - x0) / (u * 3.0)) as i32, (hh / (u * 3.5)) as i32);
            for cy in 0..rows {
                for cx in 0..cols {
                    if (hsh >> ((cx + cy * 3) % 16)) & 3 == 0 && lights.len() < 400 {
                        lights.push((x0 + u + cx as f32 * u * 3.0, hz - hh + u + cy as f32 * u * 3.5));
                    }
                }
            }
        }
    }
    p.fill(s, col, 255);
    let c = if frame % 120 < 2 { 0xFFFFFF } else { 0xFFD870 };
    for (x, y) in lights {
        s.fill_rect(x as i32, y as i32, (u * 1.4).max(1.0) as i32, (u * 1.6).max(1.0) as i32, c);
    }
}

// ---------------------------------------------------------------- interfaccia

fn unit(h: i32) -> i32 {
    (h / 30).max(8)
}

fn place_color(p: usize) -> u32 {
    match p {
        1 => GOLD,
        2 => SILVER,
        3 => BRONZE,
        _ => INK,
    }
}

fn hud<S: Surface>(s: &mut S, g: &Play, r: &Race, w: i32, h: i32) {
    let u = unit(h);
    let c = &r.cars[0];
    let big = u * 2;
    // Giro.
    let lap = format!("GIRO {}/{}", c.lap.clamp(1, r.laps), r.laps);
    art::text_shadow(s, u, u, big * 3 / 4, &lap, INK);
    // Tempo.
    let t = time_text(c.done.unwrap_or(r.t));
    let tw = art::text_w(big * 3 / 4, &t);
    art::text_shadow(s, w - tw - u, u, big * 3 / 4, &t, INK);
    if let Some(&last) = r.lap_times.last() {
        let l = format!("giro {}", time_text(last));
        let lw = art::text_w(u, &l);
        art::text_shadow(s, w - lw - u, u + big, u, &l, 0xB8C4D8);
    }
    // Oggetto.
    let bs = u * 3;
    let bx = (w - bs) / 2;
    art::round_rect(s, bx, u / 2, bs, bs, u / 2, 0x101828, 170);
    art::round_rect(s, bx + 2, u / 2 + 2, bs - 4, bs - 4, u / 2, 0xFFFFFF, 40);
    let shown = if c.roll > 0 { Some([Power::Scintilla, Power::Olio, Power::Razzo, Power::Scudo][(r.frame / 4 % 4) as usize]) } else { c.item };
    if let Some(it) = shown {
        icon(s, it, (bx + bs / 2) as f32, (u / 2 + bs / 2) as f32, bs as f32 * 0.36);
    }
    // Posizione grande.
    let pos = r.place(0);
    let ps = format!("{pos}°");
    let pw = art::text_w(big * 2, &ps);
    let of = format!("/{}", r.cars.len());
    let ow = art::text_w(big, &of);
    art::text_shadow(s, w - pw - ow - u, h - big * 2 - u, big * 2, &ps, place_color(pos));
    art::text_shadow(s, w - ow - u, h - big - u - u / 3, big, &of, INK);
    // Carica della derapata.
    if c.drift != 0 {
        let col = if c.charge > 110 { 0xFF8A2A } else if c.charge > 50 { 0x5AB4FF } else { 0xFFE070 };
        let bw = u * 8;
        art::round_rect(s, (w - bw) / 2, h - u * 2, bw, u / 2, u / 4, 0x101828, 160);
        art::round_rect(s, (w - bw) / 2, h - u * 2, bw * (c.charge.min(110) as i32) / 110, u / 2, u / 4, col, 230);
    }
    minimap(s, g, r, u, h - u * 9, u * 8);
    // Conto alla rovescia e avvisi.
    match r.phase {
        Phase::Count(n) => {
            let (txt, col) = if n > COUNT - 50 {
                ("", INK)
            } else if n > 100 {
                ("3", 0xFF5A5A)
            } else if n > 50 {
                ("2", 0xFFC93C)
            } else {
                ("1", 0x7AE07A)
            };
            if !txt.is_empty() {
                let sz = h / 4;
                let tw = art::text_w(sz, txt);
                art::text_shadow(s, (w - tw) / 2, h / 4, sz, txt, col);
            } else {
                center(s, w, h / 4, u * 2, &r.title, INK);
                let tr = &g.proj.race.tracks[r.track];
                let sub = format!("Gara {}/{}: {}", r.round + 1, r.tracks.len(), tr.name);
                center(s, w, h / 4 + u * 3, u * 3 / 2, &sub, GOLD);
            }
        }
        Phase::Run if r.t < 50 => {
            let sz = h / 5;
            center(s, w, h / 4, sz, "VIA!", 0x7AE07A);
        }
        Phase::Finish(_) => {
            center(s, w, h / 4, u * 4, "ARRIVO!", GOLD);
            let msg = format!("{pos}° posto - {}", time_text(c.done.unwrap_or(r.t)));
            center(s, w, h / 4 + u * 5, u * 2, &msg, place_color(pos));
        }
        _ => {}
    }
    if r.note.1 > 0 && !matches!(r.phase, Phase::Finish(_)) {
        center(s, w, u * 5, u * 2, &r.note.0, GOLD);
    }
}

fn center<S: Surface>(s: &mut S, w: i32, y: i32, size: i32, txt: &str, rgb: u32) {
    let tw = art::text_w(size, txt);
    art::text_shadow(s, (w - tw) / 2, y, size, txt, rgb);
}

/// Icona vettoriale dell'oggetto, centrata in (x, y), raggio `r`.
fn icon<S: Surface>(s: &mut S, it: Power, x: f32, y: f32, r: f32) {
    match it {
        Power::Scintilla => {
            let pts: Vec<(f32, f32)> = (0..10)
                .map(|i| {
                    let a = i as f32 * TAU / 10.0;
                    let rr = if i % 2 == 0 { r } else { r * 0.42 };
                    (x + sin(a) * rr, y - cos(a) * rr)
                })
                .collect();
            poly(s, &pts, 0xFFD84A, 255);
            ell(s, x, y, r * 0.25, r * 0.25, 0xFFFFFF, 255);
        }
        Power::Olio => {
            poly(s, &[(x, y - r), (x + r * 0.6, y + r * 0.2), (x - r * 0.6, y + r * 0.2)], 0x2A2438, 255);
            ell(s, x, y + r * 0.25, r * 0.62, r * 0.62, 0x2A2438, 255);
            ell(s, x - r * 0.2, y + r * 0.1, r * 0.15, r * 0.25, 0x8A7AE0, 200);
        }
        Power::Razzo => {
            let mut p = Path::new();
            p.round_rect(x - r * 0.28, y - r * 0.6, r * 0.56, r * 1.2, r * 0.2, false);
            p.fill(s, 0xD83A3A, 255);
            poly(s, &[(x - r * 0.28, y - r * 0.55), (x, y - r * 1.0), (x + r * 0.28, y - r * 0.55)], 0xF2F2F2, 255);
            poly(s, &[(x - r * 0.28, y + r * 0.2), (x - r * 0.6, y + r * 0.7), (x - r * 0.28, y + r * 0.6)], 0x8A1A1A, 255);
            poly(s, &[(x + r * 0.28, y + r * 0.2), (x + r * 0.6, y + r * 0.7), (x + r * 0.28, y + r * 0.6)], 0x8A1A1A, 255);
            ell(s, x, y + r * 0.8, r * 0.18, r * 0.25, 0xFFB03A, 255);
        }
        Power::Scudo => {
            ell(s, x, y, r, r, 0x7FE8FF, 120);
            ell(s, x, y, r * 0.75, r * 0.75, 0x7FE8FF, 120);
            ell(s, x - r * 0.3, y - r * 0.35, r * 0.2, r * 0.12, 0xFFFFFF, 220);
        }
    }
}

/// Minimappa: linea ideale e kart come puntini.
fn minimap<S: Surface>(s: &mut S, g: &Play, r: &Race, x: i32, y: i32, size: i32) {
    if r.pts.len() < 2 {
        return;
    }
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for &(px, py) in &r.pts {
        (x0, y0, x1, y1) = (x0.min(px), y0.min(py), x1.max(px), y1.max(py));
    }
    let sc = size as f32 / (x1 - x0).max(y1 - y0).max(1.0);
    let ox = x as f32 + (size as f32 - (x1 - x0) * sc) / 2.0;
    let oy = y as f32 + (size as f32 - (y1 - y0) * sc) / 2.0;
    let map = |px: f32, py: f32| (ox + (px - x0) * sc, oy + (py - y0) * sc);
    art::round_rect(s, x - 6, y - 6, size + 12, size + 12, 8, 0x101828, 120);
    let mut pts: Vec<(f32, f32)> = r.pts.iter().map(|&(a, b)| map(a, b)).collect();
    pts.push(pts[0]);
    let mut p = Path::new();
    p.polyline(&pts, (size as f32 / 22.0).max(3.0));
    p.fill(s, 0xFFFFFF, 210);
    let mut p = Path::new();
    p.polyline(&pts, (size as f32 / 40.0).max(1.5));
    p.fill(s, 0x56585F, 255);
    let (fx, fy) = pts[0];
    ell(s, fx, fy, 3.0, 3.0, 0xFFFFFF, 255);
    for (i, c) in r.cars.iter().enumerate().rev() {
        let (cx, cy) = map(c.x, c.y);
        let kd = &g.proj.race.karts[c.kart];
        let (_, cols) = art::resolve_look(&g.proj, &kd.look);
        let col = if kd.color != 0 { kd.color } else { cols[0] };
        let rad = if i == 0 { size as f32 / 22.0 } else { size as f32 / 32.0 }.max(2.5);
        if i == 0 {
            ell(s, cx, cy, rad + 2.0, rad + 2.0, 0xFFFFFF, 255);
        }
        ell(s, cx, cy, rad, rad, col, 255);
    }
}

/// Riga di tabella: posizione, ritratto, nome, valore a destra.
#[allow(clippy::too_many_arguments)]
fn row<S: Surface>(s: &mut S, g: &Play, r: &Race, e: usize, pos: usize, x: i32, y: i32, bw: i32, size: i32, val: &str) {
    let kd = &g.proj.race.karts[r.entrants[e]];
    if e == 0 {
        art::round_rect(s, x - size / 3, y - size / 5, bw + size * 2 / 3, size * 3 / 2, size / 3, 0xFFFFFF, 40);
    }
    let ps = format!("{pos}°");
    art::text_shadow(s, x, y, size, &ps, place_color(pos));
    art::portrait(s, &g.proj, &kd.look, x + size * 2, y - size / 6, size * 5 / 4);
    art::text_shadow(s, x + size * 4, y, size, &kd.name, if e == 0 { GOLD } else { INK });
    let vw = art::text_w(size, val);
    art::text_shadow(s, x + bw - vw, y, size, val, INK);
}

fn table_box<S: Surface>(s: &mut S, w: i32, h: i32, n: usize, size: i32) -> (i32, i32, i32) {
    let bw = (w * 3 / 5).max(size * 20).min(w - size * 2);
    let bh = size * 3 / 2 * (n as i32 + 3);
    let (bx, by) = ((w - bw) / 2, (h - bh) / 2);
    art::round_rect(s, bx, by, bw, bh, size / 2, 0x0E1636, 215);
    (bx + size, by + size / 2, bw - size * 2)
}

fn results<S: Surface>(s: &mut S, g: &Play, r: &Race, w: i32, h: i32) {
    let size = (unit(h) * 5 / 4).max(10);
    let (x, mut y, bw) = table_box(s, w, h, r.result.len(), size);
    let tr = &g.proj.race.tracks[r.track];
    art::text_shadow(s, x, y, size * 5 / 4, &format!("Arrivo: {}", tr.name), GOLD);
    y += size * 2;
    for (i, &e) in r.result.iter().enumerate() {
        let c = &r.cars[e];
        let val = match c.done {
            Some(t) => time_text(t),
            None => "--:--.--".into(),
        };
        let val = if r.cup { format!("{val}  +{}", POINTS.get(i).copied().unwrap_or(0)) } else { val };
        row(s, g, r, e, i + 1, x, y, bw, size, &val);
        y += size * 3 / 2;
    }
    center(s, w, y + size / 4, size * 3 / 4, "Ok per continuare", 0xB8C4D8);
}

fn standings<S: Surface>(s: &mut S, g: &Play, r: &Race, w: i32, h: i32) {
    let size = (unit(h) * 5 / 4).max(10);
    let o = r.standings();
    let (x, mut y, bw) = table_box(s, w, h, o.len(), size);
    let title = if r.round + 1 >= r.tracks.len() { format!("{}: classifica finale", r.title) } else { format!("{}: classifica dopo {} {}", r.title, r.round + 1, if r.round == 0 { "gara" } else { "gare" }) };
    art::text_shadow(s, x, y, size * 5 / 4, &title, GOLD);
    y += size * 2;
    for (i, &e) in o.iter().enumerate() {
        row(s, g, r, e, i + 1, x, y, bw, size, &format!("{} {}", r.points[e], if r.points[e] == 1 { "punto" } else { "punti" }));
        y += size * 3 / 2;
    }
    center(s, w, y + size / 4, size * 3 / 4, "Ok per continuare", 0xB8C4D8);
}
