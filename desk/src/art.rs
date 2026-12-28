//! Immagini generate: sfondo dinamico che cambia con l'ora (q048), foto di esempio della
//! libreria, copertine dei brani e fotogrammi video. Tutto deterministico e senza file:
//! servono finché non c'è un decodificatore JPEG/PNG (vedi docs/desk.md).
use crate::geom::*;
use crate::paint::Bitmap;

/// Hash intero → 0..1024.
fn hash(i: i32, seed: u32) -> i32 {
    let mut x = (i as u32).wrapping_mul(0x9E37_79B1) ^ seed.wrapping_mul(0x85EB_CA77);
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    x = x.wrapping_mul(0x297A_2D39);
    x ^= x >> 15;
    (x & 1023) as i32
}

fn hash2(x: i32, y: i32, seed: u32) -> i32 {
    hash(x.wrapping_mul(7919) ^ y.wrapping_mul(104_729), seed)
}

/// Rumore a valori 1D: `x` in 1/1024, uscita 0..1024.
fn noise1(x: i32, seed: u32) -> i32 {
    let i = x >> 10;
    let f = x & 1023;
    let s = f * f / 1024 * (3072 - 2 * f) / 1024;
    let a = hash(i, seed);
    let b = hash(i + 1, seed);
    a + (b - a) * s / 1024
}

fn fbm1(x: i32, seed: u32) -> i32 {
    (noise1(x, seed) * 4 + noise1(x * 2, seed ^ 1) * 2 + noise1(x * 4, seed ^ 2)) / 7
}

fn noise2(x: i32, y: i32, seed: u32) -> i32 {
    let (ix, iy) = (x >> 10, y >> 10);
    let (fx, fy) = (x & 1023, y & 1023);
    let sx = fx * fx / 1024 * (3072 - 2 * fx) / 1024;
    let sy = fy * fy / 1024 * (3072 - 2 * fy) / 1024;
    let a = hash2(ix, iy, seed);
    let b = hash2(ix + 1, iy, seed);
    let c = hash2(ix, iy + 1, seed);
    let d = hash2(ix + 1, iy + 1, seed);
    let top = a + (b - a) * sx / 1024;
    let bot = c + (d - c) * sx / 1024;
    top + (bot - top) * sy / 1024
}

fn lerpc(a: u32, b: u32, t: i32) -> u32 {
    mix(a | 0xFF00_0000, b | 0xFF00_0000, t.clamp(0, 255) as u32)
}

/// Colori del cielo per l'ora (alto, orizzonte), con interpolazione tra punti chiave.
fn sky_at(hour16: i32) -> (u32, u32, u32) {
    // (ora*16, alto, orizzonte, colline)
    // Carta e luce (docs/carta-e-luce.md): notte, alba, giorno, tramonto.
    const K: [(i32, u32, u32, u32); 9] = [
        (0, 0x0B1426, 0x1B2A4A, 0x141B30),
        (5 * 16, 0x1B2550, 0x5B4B7A, 0x2B2440),
        (7 * 16, 0xA98BE0, 0xF7C3A0, 0xA98AA8),
        (10 * 16, 0x4F8FDB, 0xE6EDF0, 0x6FA386),
        (16 * 16, 0x4F8FDB, 0xF0EDE0, 0x5F9378),
        (18 * 16, 0xC8607A, 0xFCC9A0, 0x5E4778),
        (19 * 16 + 8, 0x3A2F5E, 0x8A5A78, 0x2E2645),
        (21 * 16, 0x0E1830, 0x1E2C4C, 0x172440),
        (24 * 16, 0x0B1426, 0x1B2A4A, 0x141B30),
    ];
    let h = hour16.rem_euclid(24 * 16);
    let mut i = 0;
    while i + 1 < K.len() && K[i + 1].0 <= h {
        i += 1;
    }
    let (a, b) = (K[i], K[(i + 1).min(K.len() - 1)]);
    let t = if b.0 > a.0 { (h - a.0) * 255 / (b.0 - a.0) } else { 0 };
    (lerpc(a.1, b.1, t), lerpc(a.2, b.2, t), lerpc(a.3, b.3, t))
}

/// Parti dello sfondo che dipendono solo dall'ora: colori, sole o luna (posizione e raggio).
#[derive(Clone, Copy, Debug)]
pub struct WallSetup {
    pub top: u32,
    pub horizon: u32,
    pub hill: u32,
    pub day: bool,
    pub sx: i32,
    pub sy: i32,
    pub sr: i32,
    pub sun_col: u32,
}

pub fn wall_setup(w: i32, h: i32, hour16: i32) -> WallSetup {
    let (top, horizon, hill) = sky_at(hour16);
    let day = (6 * 16..20 * 16).contains(&hour16.rem_euclid(384));
    // Sole: arco da est a ovest tra le 6 e le 20; luna altrimenti.
    let arc = if day { (hour16 - 96) * 1024 / (14 * 16) } else { ((hour16 + 64).rem_euclid(384)) * 1024 / (10 * 16) };
    let sx = w * (100 + arc.clamp(0, 1024) * 800 / 1024) / 1000;
    let sy = h * 62 / 100 - (sin1024(arc.clamp(0, 1024) / 2) * h * 40 / 100) / 1024;
    let sr = (h / 22).max(3);
    let sun_col = if day { 0xFFF1C9 } else { 0xE8ECF7 };
    WallSetup { top, horizon, hill, day, sx, sy, sr, sun_col }
}

/// Sfondo dinamico: cielo dell'ora, sole o luna, quattro file di colline con prospettiva aerea.
/// Lo stesso calcolo, nella lingua GPU, è in `art_gpu` (deve restare uguale pixel per pixel).
pub fn wallpaper(w: i32, h: i32, hour16: i32) -> Bitmap {
    let mut b = Bitmap::new(w, h, 0);
    let px = &mut b.px[..];
    let WallSetup { top, horizon, hill, day, sx, sy, sr, sun_col } = wall_setup(w, h, hour16);
    let layers = 4;
    for y in 0..h {
        let v = y * 1024 / h;
        let sky = lerpc(top, horizon, (v * 255 / 700).min(255));
        for x in 0..w {
            let u = x * 1024 / w;
            let mut c = sky;
            // Bagliore del sole o della luna.
            let dx = x - sx;
            let dy = y - sy;
            let d2 = (dx * dx + dy * dy) as u32;
            let d = isqrt(d2) as i32;
            if d < sr {
                c = lerpc(c, sun_col, 255 - ((d - sr + 2).max(0) * 120));
            } else {
                let glow = (sr * 9 - d).max(0) * 90 / (sr * 9);
                c = lerpc(c, sun_col, glow);
            }
            if !day && d >= sr && hash2(x, y, 77) > 1019 && v < 600 {
                c = lerpc(c, 0xFFFFFF, 180);
            }
            // Colline: dalla più lontana alla più vicina.
            for k in 0..layers {
                let base = 560 + k * 110;
                let amp = 150 - k * 18;
                let freq = 1400 + k * 900;
                let hy = base - amp + fbm1(u * freq / 1024 + k * 5000, 11 + k as u32) * amp * 2 / 1024;
                if v >= hy {
                    let fog = 190 - k * 55; // le lontane si confondono col cielo
                    let near = mix(hill | 0xFF00_0000, if day { 0xFF2B3A55 } else { 0xFF080A14 }, (k * 70) as u32);
                    let shade = ((v - hy) * 255 / 260).min(110);
                    let col = mix(near, 0xFF000000, shade as u32 / 2);
                    c = lerpc(col, horizon, fog.max(0));
                }
            }
            px[(y * w + x) as usize] = c;
        }
    }
    b
}

/// Tipo di foto di esempio.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scene {
    Mountains,
    Beach,
    Forest,
    City,
    Flowers,
    Aurora,
    Dunes,
    Sunset,
}

pub const SCENES: [Scene; 8] = [Scene::Mountains, Scene::Beach, Scene::Forest, Scene::City, Scene::Flowers, Scene::Aurora, Scene::Dunes, Scene::Sunset];

/// Foto generata di dimensione `w`×`h`. `seed` varia colori e forme; `t` anima (video, 0..1024).
pub fn photo(scene: Scene, seed: u32, w: i32, h: i32, t: i32) -> Bitmap {
    let mut b = Bitmap::new(w, h, 0);
    let px = &mut b.px[..];
    let w1 = w.max(1);
    let h1 = h.max(1);
    let sh = (seed % 7) as i32 * 20;
    for y in 0..h {
        let v = y * 1024 / h1;
        for x in 0..w {
            let u = x * 1024 / w1;
            let c = match scene {
                Scene::Mountains => {
                    let sky = lerpc(0x4A90D9 + sh as u32, 0xDDEEF8, v * 255 / 560);
                    let ridge = 420 + fbm1(u * 3 + seed as i32 * 97, seed) * 260 / 1024;
                    let snow = ridge + 50;
                    let ridge2 = 560 + fbm1(u * 5 + 3000, seed ^ 9) * 160 / 1024;
                    let lake = 760;
                    if v > lake {
                        // riflesso con increspature
                        let rv = 2 * lake - v + (noise2(u * 40, v * 4 + t, seed) - 512) / 30;
                        let rc = if rv > ridge2 { 0x2F5D3A } else if rv > ridge { 0x6E7F99 } else { 0x7FB2E5 };
                        lerpc(rc, 0x1E4E7A, 120)
                    } else if v > ridge2 {
                        lerpc(0x3D7A44, 0x22482A, (v - ridge2) * 255 / 200)
                    } else if v > ridge {
                        if v < snow && hash2(u / 8, v / 8, seed) > 300 { 0xFFF4F7FA } else { lerpc(0x7D8CA6, 0x4C5A70, (v - ridge) * 255 / 300) }
                    } else {
                        sky
                    }
                }
                Scene::Beach => {
                    let horizon = 470;
                    let shore = 700 + (sin1024(u * 3 + t * 2) * 30 / 1024);
                    if v < horizon {
                        let sun = isqrt(((u - 700) * (u - 700) + (v - 300) * (v - 300) * 2) as u32) as i32;
                        let base = lerpc(0x5BB6F0, 0xFDE9C8, v * 255 / horizon);
                        lerpc(base, 0xFFFBEA, (180 - sun).max(0) * 2)
                    } else if v < shore {
                        let wave = (noise2(u * 30 + t * 8, v * 12, seed) > 700) as i32;
                        lerpc(0x1E8FC4, 0x52C7D8, (v - horizon) * 255 / 230 + wave * 90)
                    } else if v < shore + 20 {
                        0xFFF4FBFD
                    } else {
                        lerpc(0xF2D7A6, 0xE0BC85, noise2(u * 60, v * 60, seed) / 5)
                    }
                }
                Scene::Forest => {
                    let mut c = lerpc(0xCFE8D0, 0x8FC79A, v * 255 / 1024);
                    for k in 0..4 {
                        let spacing = 160 - k * 30;
                        let cell = (u + k * 50) / spacing;
                        let cx = cell * spacing + spacing / 2 - k * 50 + (hash(cell, seed + k as u32) - 512) / 12;
                        let top = 150 + k * 120 + hash(cell, seed ^ 5) / 8;
                        let half = (v - top).max(0) * (40 + k * 10) / 300;
                        if v > top && (u - cx).abs() < half {
                            c = lerpc(0x2E6B3A, 0x0F2E18, k * 70 + (u - cx).abs() * 2);
                        }
                    }
                    if v > 900 {
                        c = lerpc(c, 0x3D2A1C, 160);
                    }
                    c
                }
                Scene::City => {
                    let sky = lerpc(0x0D1430, 0x41306E, v * 255 / 800);
                    let bw = 70;
                    let cell = u / bw;
                    let top = 300 + hash(cell, seed) * 450 / 1024;
                    if v > top {
                        let lit = hash2(u / 14, v / 22, seed + (t / 256) as u32) > 650;
                        let edge = (u % bw) < 6 || (u % 14) < 4 || (v % 22) < 7;
                        if lit && !edge { lerpc(0xFFD27A, 0xFFB347, hash2(u, v, 3) / 8) } else { lerpc(0x161B2E, 0x0A0D18, (cell * 37 % 90) as i32) }
                    } else {
                        let moon = isqrt(((u - 800) * (u - 800) + (v - 160) * (v - 160)) as u32) as i32;
                        if moon < 50 { 0xFFF5F2E8 } else { lerpc(sky, 0xFFFFFF, if hash2(u, v, 9) > 1020 { 200 } else { 0 }) }
                    }
                }
                Scene::Flowers => {
                    let mut c = lerpc(0x6FB86B, 0x2F6E37, noise2(u * 6, v * 6, seed) / 4);
                    let cell = 220;
                    let (ix, iy) = (u / cell, v / cell);
                    for oy in -1..=1 {
                        for ox in -1..=1 {
                            let (cx_, cy_) = (ix + ox, iy + oy);
                            let fx = cx_ * cell + hash2(cx_, cy_, seed) * cell / 1024;
                            let fy = cy_ * cell + hash2(cx_, cy_, seed ^ 3) * cell / 1024;
                            let dx = u - fx;
                            let dy = v - fy;
                            let d = isqrt((dx * dx + dy * dy) as u32) as i32;
                            // Petali: raggio modulato dall'angolo (approssimato con dx, dy).
                            let ang = if dx.abs() > dy.abs() { dy * 256 / dx.abs().max(1) } else { dx * 256 / dy.abs().max(1) + 512 };
                            let r = 70 + sin1024(ang * 5 / 2) * 20 / 1024;
                            let palette = [0xF25C8C, 0xFFB12E, 0xF2F2F2, 0xB36BE6, 0xFF6F4F];
                            if d < 22 {
                                c = 0xFFF7C948;
                            } else if d < r {
                                c = lerpc(palette[(hash2(cx_, cy_, seed ^ 7) % 5) as usize], 0x000000, d * 60 / r);
                            }
                        }
                    }
                    c
                }
                Scene::Aurora => {
                    let mut c = lerpc(0x040A1C, 0x0E2A3E, v * 255 / 1024);
                    let band = 300 + (fbm1(u * 2 + t, seed) - 512) * 300 / 1024;
                    let dist = (v - band).abs();
                    if dist < 220 && v < 760 {
                        let k = (220 - dist) * 255 / 220;
                        c = lerpc(c, if v < band { 0x7CF2B5 } else { 0x4FD1C5 }, k * 3 / 4);
                    }
                    if hash2(u, v, seed) > 1018 {
                        c = lerpc(c, 0xFFFFFF, 200);
                    }
                    if v > 780 + fbm1(u * 4, seed ^ 4) * 80 / 1024 {
                        c = 0xFF050810;
                    }
                    c
                }
                Scene::Dunes => {
                    let sky = lerpc(0x6FB3E8, 0xF7E2C2, v * 255 / 500);
                    let mut c = sky;
                    for k in 0..3 {
                        let hy = 420 + k * 160 + sin1024(u + k * 300 + seed as i32 * 40) * (80 - k * 15) / 1024;
                        if v > hy {
                            let lit = sin1024(u + k * 300 + seed as i32 * 40 + 256) > 0;
                            c = lerpc(if lit { 0xF0B66E } else { 0xC98443 }, 0x8A5A2E, k * 60 + (v - hy) / 6);
                        }
                    }
                    c
                }
                Scene::Sunset => {
                    let horizon = 620;
                    let sky = lerpc(0x3A2A6E, 0xFF8A4C, v * 255 / horizon);
                    let sun = isqrt(((u - 512) * (u - 512) + (v - 560 - t / 16) * (v - 560 - t / 16)) as u32) as i32;
                    if v < horizon {
                        if sun < 90 { 0xFFFFE2A8 } else { lerpc(sky, 0xFFD38A, (300 - sun).max(0)) }
                    } else {
                        // La scia del sole: strisce distese sull'acqua, più rade lontano dal centro.
                        let streak = noise2(u * 6, v * 64 + t, seed) > 440 + (u - 512).abs() * 3;
                        if streak { 0xFFFFC27A } else { lerpc(0x5E3A6E, 0x1E1838, (v - horizon) * 255 / 400) }
                    }
                }
            };
            px[(y * w + x) as usize] = c | 0xFF00_0000;
        }
    }
    b
}

/// Copertina astratta per un brano: cerchi sfumati su gradiente.
pub fn cover(seed: u32, w: i32, h: i32) -> Bitmap {
    let pal = [
        (0xFF5F6D, 0xFFC371),
        (0x2193B0, 0x6DD5ED),
        (0x834D9B, 0xD04ED6),
        (0x11998E, 0x38EF7D),
        (0xFC4A1A, 0xF7B733),
        (0x1D2B64, 0xF8CDDA),
        (0x0F2027, 0x2C5364),
    ];
    let (a, c2) = pal[(seed % pal.len() as u32) as usize];
    let mut b = Bitmap::new(w, h, 0);
    let px = &mut b.px[..];
    for y in 0..h {
        for x in 0..w {
            let u = x * 1024 / w.max(1);
            let v = y * 1024 / h.max(1);
            let mut c = lerpc(a, c2, (u + v) * 255 / 2048);
            for k in 0..3 {
                let cx = hash(k, seed) * 1024 / 1024;
                let cy = hash(k + 9, seed) * 1024 / 1024;
                let r = 180 + hash(k + 20, seed) / 3;
                let d = isqrt(((u - cx) * (u - cx) + (v - cy) * (v - cy)) as u32) as i32;
                if d < r {
                    c = lerpc(c, 0xFFFFFF, (r - d) * 90 / r);
                }
            }
            px[(y * w + x) as usize] = c;
        }
    }
    b
}
