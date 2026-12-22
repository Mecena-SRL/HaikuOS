//! Parti di calcolo di H.264: trasformate inverse, predizione intra, interpolazione del moto.

#[inline]
pub fn clip(v: i32) -> u8 {
    v.clamp(0, 255) as u8
}

/// Trasformata inversa 4×4 sul posto (poi (x+32)>>6).
pub fn idct4(b: &mut [i32; 16]) {
    for i in 0..4 {
        let r = &mut b[i * 4..i * 4 + 4];
        let (e0, e1, e2, e3) = (r[0] + r[2], r[0] - r[2], (r[1] >> 1) - r[3], r[1] + (r[3] >> 1));
        r[0] = e0 + e3;
        r[1] = e1 + e2;
        r[2] = e1 - e2;
        r[3] = e0 - e3;
    }
    for i in 0..4 {
        let (d0, d1, d2, d3) = (b[i], b[4 + i], b[8 + i], b[12 + i]);
        let (e0, e1, e2, e3) = (d0 + d2, d0 - d2, (d1 >> 1) - d3, d1 + (d3 >> 1));
        b[i] = (e0 + e3 + 32) >> 6;
        b[4 + i] = (e1 + e2 + 32) >> 6;
        b[8 + i] = (e1 - e2 + 32) >> 6;
        b[12 + i] = (e0 - e3 + 32) >> 6;
    }
}

fn idct8_1d(d: [i32; 8]) -> [i32; 8] {
    let a0 = d[0] + d[4];
    let a4 = d[0] - d[4];
    let a2 = (d[2] >> 1) - d[6];
    let a6 = d[2] + (d[6] >> 1);
    let b0 = a0 + a6;
    let b2 = a4 + a2;
    let b4 = a4 - a2;
    let b6 = a0 - a6;
    let a1 = -d[3] + d[5] - d[7] - (d[7] >> 1);
    let a3 = d[1] + d[7] - d[3] - (d[3] >> 1);
    let a5 = -d[1] + d[7] + d[5] + (d[5] >> 1);
    let a7 = d[3] + d[5] + d[1] + (d[1] >> 1);
    let b1 = a1 + (a7 >> 2);
    let b7 = a7 - (a1 >> 2);
    let b3 = a3 + (a5 >> 2);
    let b5 = (a3 >> 2) - a5;
    [b0 + b7, b2 + b5, b4 + b3, b6 + b1, b6 - b1, b4 - b3, b2 - b5, b0 - b7]
}

/// Trasformata inversa 8×8 sul posto (poi (x+32)>>6).
pub fn idct8(b: &mut [i32; 64]) {
    for i in 0..8 {
        let mut r = [0; 8];
        r.copy_from_slice(&b[i * 8..i * 8 + 8]);
        b[i * 8..i * 8 + 8].copy_from_slice(&idct8_1d(r));
    }
    for i in 0..8 {
        let mut c = [0; 8];
        for k in 0..8 {
            c[k] = b[k * 8 + i];
        }
        let o = idct8_1d(c);
        for k in 0..8 {
            b[k * 8 + i] = (o[k] + 32) >> 6;
        }
    }
}

/// Predizione intra N×N (4 o 8) dai campioni vicini.
/// `top[0]` è l'angolo, `top[1..=2N]` la riga sopra (compreso il pezzo a destra), `left[0..N]` la colonna a sinistra.
/// Scrive N×N campioni in `out` (passo N).
pub fn pred_nxn(n: usize, mode: u8, top: &[i32], left: &[i32], have_top: bool, have_left: bool, out: &mut [u8]) {
    let p = |x: i32, y: i32| -> i32 {
        if y < 0 {
            top[(x + 1) as usize]
        } else {
            left[y as usize]
        }
    };
    let ni = n as i32;
    for y in 0..ni {
        for x in 0..ni {
            let v = match mode {
                0 => p(x, -1),
                1 => p(-1, y),
                2 => {
                    let st: i32 = (0..ni).map(|i| p(i, -1)).sum();
                    let sl: i32 = (0..ni).map(|i| p(-1, i)).sum();
                    let sh = if n == 4 { 2 } else { 3 };
                    match (have_top, have_left) {
                        (true, true) => (st + sl + ni) >> (sh + 1),
                        (true, false) => (st + (ni >> 1)) >> sh,
                        (false, true) => (sl + (ni >> 1)) >> sh,
                        _ => 128,
                    }
                }
                3 => {
                    if x == ni - 1 && y == ni - 1 {
                        (p(2 * ni - 2, -1) + 3 * p(2 * ni - 1, -1) + 2) >> 2
                    } else {
                        (p(x + y, -1) + 2 * p(x + y + 1, -1) + p(x + y + 2, -1) + 2) >> 2
                    }
                }
                4 => {
                    if x > y {
                        (p(x - y - 2, -1) + 2 * p(x - y - 1, -1) + p(x - y, -1) + 2) >> 2
                    } else if x < y {
                        (p(-1, y - x - 2) + 2 * p(-1, y - x - 1) + p(-1, y - x) + 2) >> 2
                    } else {
                        (p(0, -1) + 2 * p(-1, -1) + p(-1, 0) + 2) >> 2
                    }
                }
                5 => {
                    let z = 2 * x - y;
                    if z >= 0 && z & 1 == 0 {
                        (p(x - (y >> 1) - 1, -1) + p(x - (y >> 1), -1) + 1) >> 1
                    } else if z >= 0 {
                        (p(x - (y >> 1) - 2, -1) + 2 * p(x - (y >> 1) - 1, -1) + p(x - (y >> 1), -1) + 2) >> 2
                    } else if z == -1 {
                        (p(-1, 0) + 2 * p(-1, -1) + p(0, -1) + 2) >> 2
                    } else {
                        (p(-1, y - 2 * x - 1) + 2 * p(-1, y - 2 * x - 2) + p(-1, y - 2 * x - 3) + 2) >> 2
                    }
                }
                6 => {
                    let z = 2 * y - x;
                    if z >= 0 && z & 1 == 0 {
                        (p(-1, y - (x >> 1) - 1) + p(-1, y - (x >> 1)) + 1) >> 1
                    } else if z >= 0 {
                        (p(-1, y - (x >> 1) - 2) + 2 * p(-1, y - (x >> 1) - 1) + p(-1, y - (x >> 1)) + 2) >> 2
                    } else if z == -1 {
                        (p(-1, 0) + 2 * p(-1, -1) + p(0, -1) + 2) >> 2
                    } else {
                        (p(x - 2 * y - 1, -1) + 2 * p(x - 2 * y - 2, -1) + p(x - 2 * y - 3, -1) + 2) >> 2
                    }
                }
                7 => {
                    if y & 1 == 0 {
                        (p(x + (y >> 1), -1) + p(x + (y >> 1) + 1, -1) + 1) >> 1
                    } else {
                        (p(x + (y >> 1), -1) + 2 * p(x + (y >> 1) + 1, -1) + p(x + (y >> 1) + 2, -1) + 2) >> 2
                    }
                }
                _ => {
                    let z = x + 2 * y;
                    if z > 2 * ni - 3 {
                        p(-1, ni - 1)
                    } else if z == 2 * ni - 3 {
                        (p(-1, ni - 2) + 3 * p(-1, ni - 1) + 2) >> 2
                    } else if z & 1 == 0 {
                        (p(-1, y + (x >> 1)) + p(-1, y + (x >> 1) + 1) + 1) >> 1
                    } else {
                        (p(-1, y + (x >> 1)) + 2 * p(-1, y + (x >> 1) + 1) + p(-1, y + (x >> 1) + 2) + 2) >> 2
                    }
                }
            };
            out[y as usize * n + x as usize] = v as u8;
        }
    }
}

/// Filtra i campioni di riferimento per l'intra 8×8; `top` ha 17 voci (angolo + 16), `left` 8.
pub fn filter8(top: &mut [i32; 17], left: &mut [i32; 8], have_top: bool, have_left: bool, have_tl: bool) {
    let (t, l) = (*top, *left);
    let mut nt = t;
    let mut nl = l;
    if have_top {
        nt[1] = if have_tl { (t[0] + 2 * t[1] + t[2] + 2) >> 2 } else { (3 * t[1] + t[2] + 2) >> 2 };
        for x in 1..15 {
            nt[x + 1] = (t[x] + 2 * t[x + 1] + t[x + 2] + 2) >> 2;
        }
        nt[16] = (t[15] + 3 * t[16] + 2) >> 2;
    }
    if have_tl {
        nt[0] = if !have_top || !have_left {
            if have_top {
                (3 * t[0] + t[1] + 2) >> 2
            } else if have_left {
                (3 * t[0] + l[0] + 2) >> 2
            } else {
                t[0]
            }
        } else {
            (t[1] + 2 * t[0] + l[0] + 2) >> 2
        };
    }
    if have_left {
        nl[0] = if have_tl { (t[0] + 2 * l[0] + l[1] + 2) >> 2 } else { (3 * l[0] + l[1] + 2) >> 2 };
        for y in 1..7 {
            nl[y] = (l[y - 1] + 2 * l[y] + l[y + 1] + 2) >> 2;
        }
        nl[7] = (l[6] + 3 * l[7] + 2) >> 2;
    }
    *top = nt;
    *left = nl;
}

/// Intra 16×16 (0 V, 1 H, 2 DC, 3 piano). `top[0]` è l'angolo, `top[1..=16]` la riga sopra.
pub fn pred16(mode: u8, top: &[i32; 17], left: &[i32; 16], have_top: bool, have_left: bool, out: &mut [u8; 256]) {
    match mode {
        0 => {
            for y in 0..16 {
                for x in 0..16 {
                    out[y * 16 + x] = top[x + 1] as u8;
                }
            }
        }
        1 => {
            for y in 0..16 {
                for x in 0..16 {
                    out[y * 16 + x] = left[y] as u8;
                }
            }
        }
        2 => {
            let st: i32 = top[1..17].iter().sum();
            let sl: i32 = left.iter().sum();
            let v = match (have_top, have_left) {
                (true, true) => (st + sl + 16) >> 5,
                (true, false) => (st + 8) >> 4,
                (false, true) => (sl + 8) >> 4,
                _ => 128,
            };
            out.fill(v as u8);
        }
        _ => {
            let pt = |i: i32| if i < 0 { top[0] } else { top[(i + 1) as usize] };
            let pl = |i: i32| if i < 0 { top[0] } else { left[i as usize] };
            let (mut h, mut v) = (0, 0);
            for i in 0..8 {
                h += (i + 1) * (pt(8 + i) - pt(6 - i));
                v += (i + 1) * (pl(8 + i) - pl(6 - i));
            }
            let a = 16 * (left[15] + top[16]);
            let (b, c) = ((5 * h + 32) >> 6, (5 * v + 32) >> 6);
            for y in 0..16 {
                for x in 0..16 {
                    out[y as usize * 16 + x as usize] = clip((a + b * (x - 7) + c * (y - 7) + 16) >> 5);
                }
            }
        }
    }
}

/// Intra croma 8×8 per 4:2:0 (0 DC, 1 H, 2 V, 3 piano). `top[0]` angolo, `top[1..=8]` riga sopra.
pub fn pred_chroma(mode: u8, top: &[i32; 9], left: &[i32; 8], have_top: bool, have_left: bool, out: &mut [u8; 64]) {
    match mode {
        0 => {
            for by in 0..2 {
                for bx in 0..2 {
                    let st: i32 = top[1 + bx * 4..5 + bx * 4].iter().sum();
                    let sl: i32 = left[by * 4..by * 4 + 4].iter().sum();
                    let v = match (bx, by) {
                        (0, 0) | (1, 1) => match (have_top, have_left) {
                            (true, true) => (st + sl + 4) >> 3,
                            (true, false) => (st + 2) >> 2,
                            (false, true) => (sl + 2) >> 2,
                            _ => 128,
                        },
                        (1, 0) => {
                            if have_top {
                                (st + 2) >> 2
                            } else if have_left {
                                (sl + 2) >> 2
                            } else {
                                128
                            }
                        }
                        _ => {
                            if have_left {
                                (sl + 2) >> 2
                            } else if have_top {
                                (st + 2) >> 2
                            } else {
                                128
                            }
                        }
                    };
                    for y in 0..4 {
                        for x in 0..4 {
                            out[(by * 4 + y) * 8 + bx * 4 + x] = v as u8;
                        }
                    }
                }
            }
        }
        1 => {
            for y in 0..8 {
                for x in 0..8 {
                    out[y * 8 + x] = left[y] as u8;
                }
            }
        }
        2 => {
            for y in 0..8 {
                for x in 0..8 {
                    out[y * 8 + x] = top[x + 1] as u8;
                }
            }
        }
        _ => {
            let pt = |i: i32| if i < 0 { top[0] } else { top[(i + 1) as usize] };
            let pl = |i: i32| if i < 0 { top[0] } else { left[i as usize] };
            let (mut h, mut v) = (0, 0);
            for i in 0..4 {
                h += (i + 1) * (pt(4 + i) - pt(2 - i));
                v += (i + 1) * (pl(4 + i) - pl(2 - i));
            }
            let a = 16 * (left[7] + top[8]);
            let (b, c) = ((34 * h + 32) >> 6, (34 * v + 32) >> 6);
            for y in 0..8 {
                for x in 0..8 {
                    out[y as usize * 8 + x as usize] = clip((a + b * (x - 3) + c * (y - 3) + 16) >> 5);
                }
            }
        }
    }
}

/// Un piano di campioni 8 bit con il suo passo.
pub struct Plane<'a> {
    pub d: &'a [u8],
    pub stride: usize,
    pub w: i32,
    pub h: i32,
}

impl Plane<'_> {
    #[inline]
    fn at(&self, x: i32, y: i32) -> i32 {
        self.d[(y.clamp(0, self.h - 1) as usize) * self.stride + x.clamp(0, self.w - 1) as usize] as i32
    }
}

/// Luma a quarto di pixel: blocco `w`×`h` che parte da (`x`, `y`) in unità intere con frazione (`fx`, `fy`).
pub fn mc_luma(pl: &Plane, x: i32, y: i32, fx: i32, fy: i32, w: usize, h: usize, out: &mut [u8]) {
    // origine del blocco recuperato: (x-2, y-2), (w+5)×(h+5) campioni
    let (bw, bh) = (w + 5, h + 5);
    let mut s = [0i32; 21 * 21];
    if x >= 2 && y >= 2 && x + w as i32 + 3 <= pl.w && y + h as i32 + 3 <= pl.h {
        for j in 0..bh {
            let o = (y - 2 + j as i32) as usize * pl.stride + (x - 2) as usize;
            for (d, &v) in s[j * bw..j * bw + bw].iter_mut().zip(&pl.d[o..o + bw]) {
                *d = v as i32;
            }
        }
    } else {
        for j in 0..bh as i32 {
            for i in 0..bw as i32 {
                s[j as usize * bw + i as usize] = pl.at(x - 2 + i, y - 2 + j);
            }
        }
    }
    if fx == 0 && fy == 0 {
        for j in 0..h {
            for i in 0..w {
                out[j * w + i] = s[(j + 2) * bw + i + 2] as u8;
            }
        }
        return;
    }
    let g = |i: usize, j: usize| s[(j + 2) * bw + i + 2];
    let tap = |a: i32, b: i32, c: i32, d: i32, e: i32, f: i32| a - 5 * b + 20 * c + 20 * d - 5 * e + f;
    // metà orizzontali non arrotondate b1(i, j) per le righe j = 0..bh (colonne 0..w)
    let mut b1 = [0i32; 21 * 16];
    if fx != 0 {
        for j in 0..bh {
            let r = &s[j * bw..j * bw + bw];
            for i in 0..w {
                b1[j * w + i] = tap(r[i], r[i + 1], r[i + 2], r[i + 3], r[i + 4], r[i + 5]);
            }
        }
    }
    // metà verticali non arrotondate h1(i, j) per le colonne 0..=w
    let mut h1 = [0i32; 16 * 17];
    let hw = w + 1;
    if fy != 0 && fx != 2 {
        for j in 0..h {
            for i in 0..hw {
                let c = i + 2;
                h1[j * hw + i] = tap(s[j * bw + c], s[(j + 1) * bw + c], s[(j + 2) * bw + c], s[(j + 3) * bw + c], s[(j + 4) * bw + c], s[(j + 5) * bw + c]);
            }
        }
    }
    let bq = |i: usize, j: usize| clip((b1[(j + 2) * w + i] + 16) >> 5) as i32; // metà orizzontale in (i+½, j)
    let hq = |i: usize, j: usize| clip((h1[j * hw + i] + 16) >> 5) as i32; // metà verticale in (i, j+½)
    let jq = |i: usize, j: usize| {
        let t = tap(b1[j * w + i], b1[(j + 1) * w + i], b1[(j + 2) * w + i], b1[(j + 3) * w + i], b1[(j + 4) * w + i], b1[(j + 5) * w + i]);
        clip((t + 512) >> 10) as i32
    };
    for j in 0..h {
        for i in 0..w {
            let v = match (fx, fy) {
                (0, 0) => g(i, j),
                (1, 0) => (g(i, j) + bq(i, j) + 1) >> 1,
                (2, 0) => bq(i, j),
                (3, 0) => (g(i + 1, j) + bq(i, j) + 1) >> 1,
                (0, 1) => (g(i, j) + hq(i, j) + 1) >> 1,
                (0, 2) => hq(i, j),
                (0, 3) => (g(i, j + 1) + hq(i, j) + 1) >> 1,
                (1, 1) => (bq(i, j) + hq(i, j) + 1) >> 1,
                (2, 1) => (bq(i, j) + jq(i, j) + 1) >> 1,
                (3, 1) => (bq(i, j) + hq(i + 1, j) + 1) >> 1,
                (1, 2) => (hq(i, j) + jq(i, j) + 1) >> 1,
                (2, 2) => jq(i, j),
                (3, 2) => (jq(i, j) + hq(i + 1, j) + 1) >> 1,
                (1, 3) => (hq(i, j) + bq(i, j + 1) + 1) >> 1,
                (2, 3) => (jq(i, j) + bq(i, j + 1) + 1) >> 1,
                _ => (hq(i + 1, j) + bq(i, j + 1) + 1) >> 1,
            };
            out[j * w + i] = v as u8;
        }
    }
}

/// Croma a ottavi di pixel (bilineare).
pub fn mc_chroma(pl: &Plane, x: i32, y: i32, fx: i32, fy: i32, w: usize, h: usize, out: &mut [u8]) {
    for j in 0..h as i32 {
        for i in 0..w as i32 {
            let (a, b, c, d) = (pl.at(x + i, y + j), pl.at(x + i + 1, y + j), pl.at(x + i, y + j + 1), pl.at(x + i + 1, y + j + 1));
            out[j as usize * w + i as usize] = (((8 - fx) * (8 - fy) * a + fx * (8 - fy) * b + (8 - fx) * fy * c + fx * fy * d + 32) >> 6) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idct_dc_is_flat() {
        let mut b = [0i32; 16];
        b[0] = 64 * 5;
        idct4(&mut b);
        assert!(b.iter().all(|&v| v == 5));
        let mut b = [0i32; 64];
        b[0] = 64 * 7;
        idct8(&mut b);
        assert!(b.iter().all(|&v| v == 7));
    }

    #[test]
    fn full_pel_and_flat_areas_copy() {
        let d = alloc::vec![77u8; 32 * 32];
        let pl = Plane { d: &d, stride: 32, w: 32, h: 32 };
        let mut o = [0u8; 16 * 16];
        for fy in 0..4 {
            for fx in 0..4 {
                mc_luma(&pl, 5, 6, fx, fy, 16, 16, &mut o);
                assert!(o.iter().all(|&v| v == 77), "{fx},{fy}");
            }
        }
        mc_chroma(&pl, -3, 40, 3, 5, 8, 8, &mut o);
        assert!(o[..64].iter().all(|&v| v == 77));
    }
}
