//! Sorgenti generate: clip di prova e sfondi (`gen:`), segnaposto delle inquadrature del
//! trailer (`shot:`), effetti sonori (`sfx:`) e musiche di sottofondo (`music:`).
//! Tutto calcolato al volo: niente file, stesso risultato ovunque.
use super::font::{self, Ink};
use super::trailer::SHOTS;
use alloc::{format, vec, vec::Vec};
use prisma::audio::math::{exp, sin, sqrt};
use prisma::{Image, Pcm};

/// Clip generate: (nome, etichetta). Le prime sono clip, le `bg-` sono sfondi.
pub const CLIPS: [(&str, &str); 13] = [
    ("bars", "Barre colore"),
    ("countdown", "Conto alla rovescia"),
    ("sky", "Cielo e nuvole"),
    ("bokeh", "Luci sfocate"),
    ("waves", "Onde astratte"),
    ("green", "Schermo verde"),
    ("blue", "Schermo blu"),
    ("bg-night", "Notte"),
    ("bg-sunset", "Tramonto"),
    ("bg-mist", "Nebbia"),
    ("bg-paper", "Carta"),
    ("bg-ink", "Inchiostro"),
    ("bg-ocean", "Oceano"),
];
pub const SFX: [(&str, &str); 8] =
    [("whoosh", "Fruscio"), ("ding", "Campanello"), ("pop", "Pop"), ("drum", "Tamburo"), ("applause", "Applausi"), ("rain", "Pioggia"), ("riser", "Crescendo"), ("boom", "Boato")];
pub const MUSIC: [(&str, &str); 4] = [("sereno", "Sereno"), ("allegro", "Allegro"), ("epico", "Epico"), ("notturno", "Notturno")];
/// Frequenza dei suoni generati e del missaggio.
pub const RATE: u32 = 48_000;

fn hash(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7FEB_352D);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846C_A68B);
    x ^ x >> 16
}
fn rnd(i: u32) -> f32 {
    (hash(i) & 0xFFFF) as f32 / 65535.0
}
fn rgb(r: f32, g: f32, b: f32) -> u32 {
    let c = |v: f32| (v.clamp(0.0, 1.0) * 255.0) as u32;
    0xFF00_0000 | c(r) << 16 | c(g) << 8 | c(b)
}
fn lerp(a: u32, b: u32, t: f32) -> u32 {
    let t = (t.clamp(0.0, 1.0) * 255.0) as u32;
    font::mix(a, b, t)
}
/// Rumore di valore liscio in 2D, 0..1.
fn noise(x: f32, y: f32, seed: u32) -> f32 {
    let (xi, yi) = (prisma::audio::math::floor(x), prisma::audio::math::floor(y));
    let (fx, fy) = (x - xi, y - yi);
    let (sx, sy) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
    let h = |i: f32, j: f32| rnd((i as i32 as u32).wrapping_mul(73_856_093) ^ (j as i32 as u32).wrapping_mul(19_349_663) ^ seed);
    let a = h(xi, yi) + (h(xi + 1.0, yi) - h(xi, yi)) * sx;
    let b = h(xi, yi + 1.0) + (h(xi + 1.0, yi + 1.0) - h(xi, yi + 1.0)) * sx;
    a + (b - a) * sy
}

fn each(w: u32, h: u32, f: impl Fn(f32, f32) -> u32) -> Image {
    let mut img = Image::new(w, h);
    let (fw, fh) = (w.max(1) as f32, h.max(1) as f32);
    for y in 0..h {
        for x in 0..w {
            img.px[(y * w + x) as usize] = f((x as f32 + 0.5) / fw, (y as f32 + 0.5) / fh);
        }
    }
    img
}

/// Gradiente verticale a tre colori con una luce morbida che si sposta piano.
fn backdrop(top: u32, mid: u32, bot: u32, glow: u32, ms: u32, w: u32, h: u32) -> Image {
    let t = ms as f32 / 9000.0;
    let (gx, gy) = (0.3 + 0.4 * (0.5 + 0.5 * sin(t)), 0.35);
    let aspect = w as f32 / h.max(1) as f32;
    each(w, h, |u, v| {
        let c = if v < 0.5 { lerp(top, mid, v * 2.0) } else { lerp(mid, bot, v * 2.0 - 1.0) };
        let (dx, dy) = ((u - gx) * aspect, v - gy);
        lerp(c, glow, 0.55 * exp(-(dx * dx + dy * dy) * 4.0))
    })
}

/// Fotogramma di `gen:<nome>` a `ms`.
pub fn frame(name: &str, ms: u32, w: u32, h: u32) -> Option<Image> {
    let (w, h) = (w.max(2), h.max(2));
    let t = ms as f32 / 1000.0;
    let k = h as f32 / 12.0;
    Some(match name {
        "bars" => {
            const C: [u32; 7] = [0xFFC0C0C0, 0xFFC0C000, 0xFF00C0C0, 0xFF00C000, 0xFFC000C0, 0xFFC00000, 0xFF0000C0];
            let mut img = each(w, h, |u, v| {
                if v < 0.67 {
                    C[((u * 7.0) as usize).min(6)]
                } else if v < 0.75 {
                    C[6 - ((u * 7.0) as usize).min(6)]
                } else {
                    lerp(0xFF101010, 0xFFF0F0F0, u)
                }
            });
            let tc = format!("00:00:{:02}:{:02}", ms / 1000 % 60, ms / 40 % 25);
            let ink = Ink { size: k * 0.9, weight: 0.13, track: 0.12 };
            let x = (w as f32 - font::width(&tc, ink)) / 2.0;
            fill(&mut img, x - k * 0.4, h as f32 * 0.82 - k * 0.3, font::width(&tc, ink) + k * 0.8, k * 1.5, 0xC0000000);
            font::draw(&mut img, &tc, x, h as f32 * 0.82, ink, 0xFFFFFFFF, false);
            img
        }
        "countdown" => {
            let n = 5 - (ms / 1000).min(4);
            let a = (ms % 1000) as f32 / 1000.0 * core::f32::consts::TAU;
            let (cx, cy, r) = (w as f32 / 2.0, h as f32 / 2.0, h as f32 * 0.36);
            let mut img = each(w, h, |u, v| {
                let (dx, dy) = ((u - 0.5) * w as f32, (v - 0.5) * h as f32);
                let ang = prisma::audio::math::fract((atan2(dx, -dy) / core::f32::consts::TAU) + 1.0) * core::f32::consts::TAU;
                let d = sqrt(dx * dx + dy * dy);
                let base = if d < r && ang < a { 0xFF8A8A8A } else { 0xFF5A5A5A };
                lerp(base, 0xFF202020, d / (w as f32))
            });
            let segs = [[0.0, cy, w as f32, cy], [cx, 0.0, cx, h as f32]];
            font::stroke(&mut img, &segs, (k * 0.05).max(0.6), 0xFF1A1A1A, 0.0);
            font::stroke(&mut img, &circle(cx, cy, r, 48), (k * 0.08).max(0.8), 0xFFEDEDED, 0.0);
            font::stroke(&mut img, &circle(cx, cy, r * 0.82, 48), (k * 0.05).max(0.6), 0xFFD0D0D0, 0.0);
            let s = format!("{n}");
            let ink = Ink { size: h as f32 * 0.42, weight: 0.1, track: 0.0 };
            font::draw(&mut img, &s, cx - font::width(&s, ink) / 2.0, cy - ink.size / 2.0, ink, 0xFFFFFFFF, true);
            img
        }
        "sky" => each(w, h, |u, v| {
            let sky = lerp(0xFF3C7FD1, 0xFFBFE0F7, v * 1.3);
            let n = noise(u * 5.0 + t * 0.15, v * 9.0, 7) * 0.6 + noise(u * 11.0 + t * 0.3, v * 19.0, 9) * 0.4;
            let cl = ((n - 0.5) * 3.0 * (1.0 - v)).clamp(0.0, 1.0);
            lerp(sky, 0xFFFFFFFF, cl)
        }),
        "bokeh" => {
            let mut img = backdrop(0xFF0B0F24, 0xFF1B1540, 0xFF2A0F2E, 0xFF40306A, ms, w, h);
            for i in 0..26u32 {
                let r = (0.03 + 0.07 * rnd(i * 3)) * h as f32;
                let x = (rnd(i * 5 + 1) + t * 0.01 * (rnd(i) - 0.5)) * w as f32;
                let y = prisma::audio::math::fract(rnd(i * 7 + 2) - t * (0.02 + 0.04 * rnd(i * 11))) * (h as f32 + 2.0 * r) - r;
                let col = [0xFFFFC46B, 0xFFFF7A90, 0xFF8FD3FF, 0xFFFFF1C9][(hash(i) % 4) as usize];
                disc(&mut img, x, y, r, col, 0.22 + 0.3 * rnd(i * 13));
            }
            img
        }
        "waves" => each(w, h, |u, v| {
            let mut c = lerp(0xFF101935, 0xFF2C1650, u);
            for j in 0..5 {
                let jf = j as f32;
                let y = 0.35 + jf * 0.1 + 0.06 * sin(u * (4.0 + jf) + t * (0.6 + jf * 0.2) + jf);
                if v > y {
                    c = lerp(c, [0xFF2E6BFF, 0xFF7A4DFF, 0xFFE0559B, 0xFFFF8A5B, 0xFFFFC857][j], 0.35);
                }
            }
            c
        }),
        "green" | "blue" => {
            let bg = if name == "green" { 0xFF00B140 } else { 0xFF0047BB };
            let mut img = each(w, h, |_, _| bg);
            let (cx, cy) = (w as f32 * (0.5 + 0.3 * sin(t * 1.3)), h as f32 * (0.55 + 0.2 * sin(t * 2.1 + 1.0)));
            let r = h as f32 * 0.16;
            for y in (cy - r) as i32..(cy + r) as i32 + 1 {
                for x in (cx - r) as i32..(cx + r) as i32 + 1 {
                    let (dx, dy) = (x as f32 - cx, y as f32 - cy);
                    let d = sqrt(dx * dx + dy * dy);
                    if d < r && x >= 0 && y >= 0 && (x as u32) < w && (y as u32) < h {
                        let l = 1.0 - sqrt(((dx + r * 0.4) * (dx + r * 0.4) + (dy + r * 0.4) * (dy + r * 0.4)) / (r * r * 4.0));
                        img.px[(y as u32 * w + x as u32) as usize] = rgb(1.0 * l + 0.2, 0.55 * l + 0.1, 0.15 * l);
                    }
                }
            }
            let star = star(w as f32 * 0.22, h as f32 * 0.3 + h as f32 * 0.05 * sin(t * 3.0), h as f32 * 0.1, t);
            font::stroke(&mut img, &star, (k * 0.12).max(1.0), 0xFFFFFFFF, 0.0);
            img
        }
        "bg-night" => backdrop(0xFF060A1A, 0xFF0F1A3A, 0xFF1D2B55, 0xFF3A4E8C, ms, w, h),
        "bg-sunset" => backdrop(0xFF2B1A4A, 0xFFC0466B, 0xFFF6A15A, 0xFFFFD58A, ms, w, h),
        "bg-mist" => backdrop(0xFFDCE3EA, 0xFFC4CED8, 0xFF9AA8B6, 0xFFFFFFFF, ms, w, h),
        "bg-paper" => {
            let mut img = backdrop(0xFFF4EBDD, 0xFFEDE1CF, 0xFFE2D3BC, 0xFFFFF8EC, ms, w, h);
            for (i, p) in img.px.iter_mut().enumerate() {
                *p = lerp(*p, 0xFF8A7A60, rnd(i as u32) * 0.06);
            }
            img
        }
        "bg-ink" => backdrop(0xFF050505, 0xFF111111, 0xFF1C1C1C, 0xFF3A3A3A, ms, w, h),
        "bg-ocean" => backdrop(0xFF03263A, 0xFF07546E, 0xFF0B8A8F, 0xFF6FE0D2, ms, w, h),
        _ => return None,
    })
}

/// Segnaposto di un'inquadratura del trailer: lavagna scura, sagoma e nome del tipo.
pub fn shot(kind: &str, w: u32, h: u32) -> Option<Image> {
    let i = SHOTS.iter().position(|s| s.0 == kind)?;
    let mut img = backdrop(0xFF2A2F3A, 0xFF1F232C, 0xFF14171D, 0xFF3A4252, 0, w, h);
    let (fw, fh) = (w as f32, h as f32);
    let line = (fh / 90.0).max(1.0);
    let ground = fh * 0.78;
    let col = 0xFF9AA4B8;
    let person = |img: &mut Image, x: f32, s: f32| {
        // testa e spalle, piedi sulla linea di terra
        let head = circle(x, ground - s * 0.86, s * 0.12, 20);
        font::stroke(img, &head, line, col, 0.0);
        font::stroke(
            img,
            &[
                [x - s * 0.2, ground, x - s * 0.2, ground - s * 0.55],
                [x - s * 0.2, ground - s * 0.55, x, ground - s * 0.7],
                [x, ground - s * 0.7, x + s * 0.2, ground - s * 0.55],
                [x + s * 0.2, ground - s * 0.55, x + s * 0.2, ground],
            ],
            line,
            col,
            0.0,
        );
    };
    match i {
        0 => {
            font::stroke(&mut img, &[[0.0, ground, fw, ground], [fw * 0.1, ground, fw * 0.3, fh * 0.45], [fw * 0.3, fh * 0.45, fw * 0.45, ground]], line, col, 0.0);
            person(&mut img, fw * 0.62, fh * 0.18);
        }
        1 => person(&mut img, fw / 2.0, fh * 0.5),
        2 => {
            let s = fh * 0.95;
            font::stroke(&mut img, &circle(fw / 2.0, fh * 0.45, s * 0.2, 32), line * 1.3, col, 0.0);
            font::stroke(
                &mut img,
                &[
                    [fw / 2.0 - s * 0.45, fh, fw / 2.0 - s * 0.25, fh * 0.75],
                    [fw / 2.0 - s * 0.25, fh * 0.75, fw / 2.0 + s * 0.25, fh * 0.75],
                    [fw / 2.0 + s * 0.25, fh * 0.75, fw / 2.0 + s * 0.45, fh],
                ],
                line * 1.3,
                col,
                0.0,
            );
        }
        3 => {
            for (x, s) in [(0.35, 0.4), (0.5, 0.46), (0.65, 0.4)] {
                person(&mut img, fw * x, fh * s);
            }
        }
        4 => {
            person(&mut img, fw * 0.55, fh * 0.42);
            for j in 0..3 {
                let y = ground - fh * (0.15 + 0.1 * j as f32);
                font::stroke(&mut img, &[[fw * 0.2, y, fw * 0.42, y]], line, col, 0.0);
            }
        }
        _ => {
            font::stroke(
                &mut img,
                &[[0.0, ground, fw * 0.25, fh * 0.4], [fw * 0.25, fh * 0.4, fw * 0.45, fh * 0.6], [fw * 0.45, fh * 0.6, fw * 0.7, fh * 0.3], [fw * 0.7, fh * 0.3, fw, ground]],
                line,
                col,
                0.0,
            );
            font::stroke(&mut img, &circle(fw * 0.8, fh * 0.18, fh * 0.06, 20), line, col, 0.0);
        }
    }
    let label = SHOTS[i].1;
    let ink = Ink { size: fh / 16.0, weight: 0.12, track: 0.18 };
    font::draw(&mut img, label, (fw - font::width(label, ink)) / 2.0, fh * 0.87, ink, 0xFFE6EAF2, false);
    Some(img)
}

fn fill(img: &mut Image, x: f32, y: f32, w: f32, h: f32, argb: u32) {
    let (x0, y0) = (x.max(0.0) as u32, y.max(0.0) as u32);
    let (x1, y1) = (((x + w) as u32).min(img.w), ((y + h) as u32).min(img.h));
    for yy in y0..y1 {
        for xx in x0..x1 {
            let p = &mut img.px[(yy * img.w + xx) as usize];
            *p = font::mix(*p, argb, argb >> 24);
        }
    }
}
pub(super) fn fill_rect(img: &mut Image, x: f32, y: f32, w: f32, h: f32, argb: u32) {
    fill(img, x, y, w, h, argb)
}

/// Disco morbido sommato (luce).
fn disc(img: &mut Image, cx: f32, cy: f32, r: f32, c: u32, a: f32) {
    let (x0, y0) = ((cx - r).max(0.0) as i32, (cy - r).max(0.0) as i32);
    let (x1, y1) = (((cx + r) as i32 + 1).min(img.w as i32), ((cy + r) as i32 + 1).min(img.h as i32));
    for y in y0..y1 {
        for x in x0..x1 {
            let d = sqrt((x as f32 - cx) * (x as f32 - cx) + (y as f32 - cy) * (y as f32 - cy)) / r;
            if d < 1.0 {
                let k = a * (1.0 - d * d * d * d).min(1.0) * if d > 0.9 { 1.3 } else { 1.0 };
                let p = &mut img.px[(y as u32 * img.w + x as u32) as usize];
                let add = |s: u32| ((((*p >> s) & 255) as f32 + ((c >> s) & 255) as f32 * k).min(255.0)) as u32;
                *p = 0xFF00_0000 | add(16) << 16 | add(8) << 8 | add(0);
            }
        }
    }
}

pub(super) fn circle(cx: f32, cy: f32, r: f32, n: usize) -> Vec<[f32; 4]> {
    let p = |i: usize| {
        let a = i as f32 / n as f32 * core::f32::consts::TAU;
        (cx + r * prisma::audio::math::cos(a), cy + r * sin(a))
    };
    (0..n).map(|i| [p(i).0, p(i).1, p(i + 1).0, p(i + 1).1]).collect()
}

fn star(cx: f32, cy: f32, r: f32, t: f32) -> Vec<[f32; 4]> {
    let p = |i: usize| {
        let a = i as f32 * core::f32::consts::TAU * 2.0 / 5.0 + t;
        (cx + r * sin(a), cy - r * prisma::audio::math::cos(a))
    };
    (0..5).map(|i| [p(i).0, p(i).1, p(i + 1).0, p(i + 1).1]).collect()
}

fn atan2(y: f32, x: f32) -> f32 {
    // approssimazione con errore < 0,005 rad
    let (ax, ay) = (x.abs(), y.abs());
    let a = ax.min(ay) / ax.max(ay).max(1e-9);
    let s = a * a;
    let mut r = ((-0.046_496_47 * s + 0.159_314_22) * s - 0.327_622_76) * s * a + a;
    if ay > ax {
        r = core::f32::consts::FRAC_PI_2 - r;
    }
    if x < 0.0 {
        r = core::f32::consts::PI - r;
    }
    if y < 0.0 {
        -r
    } else {
        r
    }
}

// ---------------------------------------------------------------- suoni

/// Effetto sonoro `sfx:<nome>`, mono a `RATE`.
pub fn sfx(name: &str) -> Option<Pcm> {
    let r = RATE as f32;
    let (len, f): (f32, &dyn Fn(f32, u32) -> f32) = match name {
        "whoosh" => (1.0, &|t, i| (rnd(i) - 0.5) * sin(t * core::f32::consts::PI) * (0.4 + 0.6 * lowpass_hint(t))),
        "ding" => (1.6, &|t, _| (sin(t * 1760.0 * core::f32::consts::TAU) * 0.6 + sin(t * 2637.0 * core::f32::consts::TAU) * 0.25) * exp(-t * 3.0)),
        "pop" => (0.25, &|t, _| sin(t * (900.0 - t * 2400.0) * core::f32::consts::TAU) * exp(-t * 28.0)),
        "drum" => (0.6, &|t, i| sin(t * (150.0 - t * 140.0) * core::f32::consts::TAU) * exp(-t * 7.0) + (rnd(i) - 0.5) * 0.3 * exp(-t * 40.0)),
        "applause" => (3.0, &|t, i| (rnd(i) - 0.5) * (0.4 + 0.6 * rnd(i / 1600)) * (t * 3.0).min(1.0) * ((3.0 - t) * 1.5).min(1.0)),
        "rain" => (4.0, &|t, i| (rnd(i) - 0.5) * 0.35 * (t * 2.0).min(1.0) * ((4.0 - t) * 2.0).min(1.0) + if hash(i / 900) % 23 == 0 { (rnd(i) - 0.5) * exp(-((i % 900) as f32) / 90.0) } else { 0.0 }),
        "riser" => (2.0, &|t, i| (sin(t * (200.0 + t * t * 400.0) * core::f32::consts::TAU) * 0.5 + (rnd(i) - 0.5) * 0.4 * t / 2.0) * (t / 2.0)),
        "boom" => (2.0, &|t, i| (sin(t * (60.0 - t * 15.0) * core::f32::consts::TAU) * 0.9 + (rnd(i) - 0.5) * 0.5 * exp(-t * 10.0)) * exp(-t * 2.2)),
        _ => return None,
    };
    let n = (len * r) as usize;
    let mut data: Vec<i16> = (0..n).map(|i| (f(i as f32 / r, i as u32) * 20_000.0).clamp(-32767.0, 32767.0) as i16).collect();
    if name == "whoosh" || name == "rain" || name == "applause" {
        // rumore più morbido: media mobile corta
        let mut acc = 0i32;
        for i in 0..data.len() {
            acc += data[i] as i32 - if i >= 6 { data[i - 6] as i32 } else { 0 };
            data[i] = (acc / 3).clamp(-32767, 32767) as i16;
        }
    }
    Some(Pcm { rate: RATE, channels: 1, data })
}

/// Suono d'ambiente di `secs` secondi (mono, a `RATE`): rumore filtrato che sale e scende
/// come la risacca, con un ritmo che dipende da `seed`. Serve ai filmati senza audio vero.
pub fn ambient(seed: u32, secs: u32) -> Pcm {
    let n = (secs.clamp(1, 600) * RATE) as usize;
    let per = 4.0 + (seed % 5) as f32 * 0.9;
    let (mut lo, mut lo2) = (0.0f32, 0.0f32);
    let data = (0..n)
        .map(|i| {
            let t = i as f32 / RATE as f32;
            let x = rnd(i as u32 ^ seed.wrapping_mul(0x9E37_79B9)) - 0.5;
            lo += (x - lo) * 0.08;
            lo2 += (lo - lo2) * 0.3;
            let s = 0.5 + 0.5 * sin(t / per * core::f32::consts::TAU + seed as f32);
            let env = 0.25 + 0.75 * s * s * (0.8 + 0.2 * sin(t * 0.37 + seed as f32 * 1.7));
            (lo2 * env * 90_000.0).clamp(-32767.0, 32767.0) as i16
        })
        .collect();
    Pcm { rate: RATE, channels: 1, data }
}

fn lowpass_hint(t: f32) -> f32 {
    1.0 - (t - 0.5).abs() * 2.0
}

/// Musica `music:<nome>`: un giro di accordi di 16 battute (si ripete sotto il filmato),
/// stereo a `RATE`: pad morbido, basso e arpeggio.
pub fn music(name: &str) -> Option<Pcm> {
    // (bpm, accordi come fondamentali MIDI, minore?, arpeggio in sedicesimi?)
    let (bpm, roots, minor, fast): (f32, [u8; 4], bool, bool) = match name {
        "sereno" => (84.0, [60, 67, 69, 65], false, false),
        "allegro" => (124.0, [62, 67, 64, 69], false, true),
        "epico" => (96.0, [57, 53, 60, 55], true, true),
        "notturno" => (70.0, [57, 62, 64, 57], true, false),
        _ => return None,
    };
    let beat = 60.0 / bpm;
    let n = (16.0 * beat * RATE as f32) as usize;
    let mut l = vec![0f32; n];
    let mut r = vec![0f32; n];
    let hz = |m: f32| 440.0 * prisma::audio::math::exp2((m - 69.0) / 12.0);
    let mut note = |start: f32, len: f32, m: f32, amp: f32, pan: f32, soft: bool| {
        let (a, f) = ((start * RATE as f32) as usize, hz(m));
        let k = (len * RATE as f32) as usize;
        for i in 0..k.min(n.saturating_sub(a)) {
            let t = i as f32 / RATE as f32;
            let env = if soft { (t * 3.0).min(1.0) * ((len - t) * 3.0).min(1.0) } else { (t * 200.0).min(1.0) * exp(-t * 4.0) };
            let ph = t * f * core::f32::consts::TAU;
            let v = if soft { sin(ph) * 0.6 + sin(ph * 2.0) * 0.15 + sin(ph * 1.003) * 0.3 } else { sin(ph) + sin(ph * 3.0) * 0.12 } * env * amp;
            l[a + i] += v * (1.0 - pan);
            r[a + i] += v * pan;
        }
    };
    for bar in 0..4 {
        let root = roots[bar] as f32;
        let third = if minor || matches!(roots[bar] % 12, 2 | 4 | 9) { 3.0 } else { 4.0 };
        let chord = [root, root + third, root + 7.0, root + 12.0];
        let t0 = bar as f32 * 4.0 * beat;
        for (j, &m) in chord[..3].iter().enumerate() {
            note(t0, 4.0 * beat, m, 0.10, 0.3 + 0.2 * j as f32, true);
        }
        note(t0, 2.0 * beat, root - 24.0, 0.28, 0.5, false);
        note(t0 + 2.0 * beat, 2.0 * beat, root - 17.0, 0.22, 0.5, false);
        let steps = if fast { 16 } else { 8 };
        for s in 0..steps {
            let m = chord[[0, 1, 2, 3, 2, 1, 2, 3][s % 8]] + 12.0;
            note(t0 + s as f32 * 4.0 * beat / steps as f32, beat * 0.9, m, 0.12, if s % 2 == 0 { 0.35 } else { 0.65 }, false);
        }
    }
    let peak = l.iter().chain(&r).fold(1e-6f32, |m, v| m.max(v.abs()));
    let g = 22_000.0 / peak;
    let data = l.iter().zip(&r).flat_map(|(a, b)| [(a * g) as i16, (b * g) as i16]).collect();
    Some(Pcm { rate: RATE, channels: 2, data })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_source_renders() {
        for (n, _) in CLIPS {
            let a = frame(n, 0, 64, 36).unwrap();
            let b = frame(n, 1700, 64, 36).unwrap();
            assert_eq!(a.px.len(), 64 * 36, "{n}");
            if !n.starts_with("bg-") {
                assert_ne!(a.px, b.px, "{n} non si muove");
            }
        }
        for (n, _) in SHOTS {
            assert!(shot(n, 64, 36).is_some());
        }
        assert!(frame("boh", 0, 8, 8).is_none());
        for (n, _) in SFX {
            let p = sfx(n).unwrap();
            assert!(p.data.iter().any(|&s| s.abs() > 2000), "{n} muto");
        }
        for (n, _) in MUSIC {
            let p = music(n).unwrap();
            assert!(p.frames() > RATE as usize * 6 && p.data.iter().any(|&s| s.abs() > 10_000), "{n}");
        }
    }

    #[test]
    fn ambient_swells() {
        let a = ambient(3, 10);
        assert_eq!(a.frames(), 10 * RATE as usize);
        // risacca: l'energia per secondo sale e scende
        let e: Vec<u64> = a.data.chunks(RATE as usize).map(|c| c.iter().map(|s| s.unsigned_abs() as u64).sum()).collect();
        let (lo, hi) = (*e.iter().min().unwrap(), *e.iter().max().unwrap());
        assert!(lo > 0 && hi > lo * 2, "{e:?}");
    }

    #[test]
    fn angle() {
        use core::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};
        for (y, x, want) in [(1.0, 1.0, FRAC_PI_4), (1.0, -1.0, 3.0 * FRAC_PI_4), (-1.0, 1e-6, -FRAC_PI_2), (0.0, -1.0, PI), (-0.5, -0.5, -3.0 * FRAC_PI_4)] {
            assert!((atan2(y, x) - want).abs() < 0.01, "{y} {x}");
        }
    }
}
