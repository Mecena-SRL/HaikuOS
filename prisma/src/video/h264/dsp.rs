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

/// Lato della copia di un'area che esce dal piano: 21 pixel al più, con margine.
const PAD: usize = 24;

impl<'a> Plane<'a> {
    /// L'area `w`×`h` che parte da (`x`, `y`) e il suo passo. Se esce dal piano è una copia in `pad`, coi bordi ripetuti.
    fn area<'b>(&self, x: i32, y: i32, w: usize, h: usize, pad: &'b mut [u8; PAD * 21]) -> (&'b [u8], usize)
    where
        'a: 'b,
    {
        if x >= 0 && y >= 0 && x + w as i32 <= self.w && y + h as i32 <= self.h {
            return (&self.d[y as usize * self.stride + x as usize..], self.stride);
        }
        for (j, o) in pad.chunks_exact_mut(PAD).take(h).enumerate() {
            let r = &self.d[(y + j as i32).clamp(0, self.h - 1) as usize * self.stride..][..self.w as usize];
            for (i, o) in o[..w].iter_mut().enumerate() {
                *o = r[(x + i as i32).clamp(0, self.w - 1) as usize];
            }
        }
        (pad, PAD)
    }
}

/// Luma a quarto di pixel: blocco `w`×`h` che parte da (`x`, `y`) in unità intere con frazione (`fx`, `fy`).
#[allow(clippy::too_many_arguments)]
pub fn mc_luma(pl: &Plane, x: i32, y: i32, fx: usize, fy: usize, w: usize, h: usize, out: &mut [u8], os: usize) {
    let mut pad = [0; PAD * 21];
    // L'origine dell'area è (x-2, y-2), per i sei campioni del filtro.
    let (s, st) = pl.area(x - 2, y - 2, w + 5, h + 5, &mut pad);
    match w {
        16 => luma::<16>(s, st, fx, fy, h, out, os),
        8 => luma::<8>(s, st, fx, fy, h, out, os),
        _ => luma::<4>(s, st, fx, fy, h, out, os),
    }
}

#[inline(always)]
fn tap(a: i16, b: i16, c: i16, d: i16, e: i16, f: i16) -> i16 {
    (a + f) - 5 * (b + e) + 20 * (c + d)
}

fn luma<const W: usize>(s: &[u8], st: usize, fx: usize, fy: usize, h: usize, out: &mut [u8], os: usize) {
    // Righe contate dal blocco: 0 è la prima, da -2 in su quelle del filtro.
    let full = |j: usize, dx: usize| -> [u8; W] {
        let r = &s[(j + 2) * st + 2 + dx..][..W];
        core::array::from_fn(|i| r[i])
    };
    let wide = |r: &[u8]| -> [i16; W] {
        let (a, b, c, d, e, f) = (&r[..W], &r[1..W + 1], &r[2..W + 2], &r[3..W + 3], &r[4..W + 4], &r[5..W + 5]);
        core::array::from_fn(|i| tap(a[i] as i16, b[i] as i16, c[i] as i16, d[i] as i16, e[i] as i16, f[i] as i16))
    };
    let round = |t: [i16; W]| -> [u8; W] { core::array::from_fn(|i| ((t[i] + 16) >> 5).clamp(0, 255) as u8) };
    let hor = |j: usize| round(wide(&s[(j + 2) * st..][..W + 5]));
    let ver = |j: usize, dx: usize| -> [u8; W] {
        let r: [&[u8]; 6] = core::array::from_fn(|k| &s[(j + k) * st + 2 + dx..][..W]);
        round(core::array::from_fn(|i| tap(r[0][i] as i16, r[1][i] as i16, r[2][i] as i16, r[3][i] as i16, r[4][i] as i16, r[5][i] as i16)))
    };
    let avg = |a: [u8; W], b: [u8; W]| -> [u8; W] { core::array::from_fn(|i| ((a[i] as u16 + b[i] as u16 + 1) >> 1) as u8) };
    let mut put = |j: usize, v: [u8; W]| out[j * os..][..W].copy_from_slice(&v);
    // Verso destra o verso il basso: il vicino intero o mezzo è quello dopo.
    let (dx, dy) = ((fx == 3) as usize, (fy == 3) as usize);
    match (fx, fy) {
        (0, 0) => (0..h).for_each(|j| put(j, full(j, 0))),
        (2, 0) => (0..h).for_each(|j| put(j, hor(j))),
        (_, 0) => (0..h).for_each(|j| put(j, avg(full(j, dx), hor(j)))),
        (0, 2) => (0..h).for_each(|j| put(j, ver(j, 0))),
        (0, _) => (0..h).for_each(|j| put(j, avg(full(j + dy, 0), ver(j, 0)))),
        (2, _) | (_, 2) => {
            // Il centro: prima in orizzontale senza arrotondare, poi in verticale.
            let mut t = [[0i16; W]; 21];
            for (j, t) in t[..h + 5].iter_mut().enumerate() {
                *t = wide(&s[j * st..][..W + 5]);
            }
            for j in 0..h {
                let r: &[[i16; W]; 6] = t[j..j + 6].try_into().unwrap();
                let v: [u8; W] = core::array::from_fn(|i| {
                    let t = |k: usize| r[k][i] as i32;
                    ((t(0) + t(5) - 5 * (t(1) + t(4)) + 20 * (t(2) + t(3)) + 512) >> 10).clamp(0, 255) as u8
                });
                put(j, match (fx, fy) {
                    (2, 2) => v,
                    (2, _) => avg(v, round(t[j + 2 + dy])),
                    _ => avg(v, ver(j, dx)),
                });
            }
        }
        _ => (0..h).for_each(|j| put(j, avg(hor(j + dy), ver(j, dx)))),
    }
}

/// Croma a ottavi di pixel (bilineare).
#[allow(clippy::too_many_arguments)]
pub fn mc_chroma(pl: &Plane, x: i32, y: i32, fx: u16, fy: u16, w: usize, h: usize, out: &mut [u8], os: usize) {
    let mut pad = [0; PAD * 21];
    let (s, st) = pl.area(x, y, w + 1, h + 1, &mut pad);
    match w {
        8 => chroma::<8>(s, st, fx, fy, h, out, os),
        4 => chroma::<4>(s, st, fx, fy, h, out, os),
        _ => chroma::<2>(s, st, fx, fy, h, out, os),
    }
}

fn chroma<const W: usize>(s: &[u8], st: usize, fx: u16, fy: u16, h: usize, out: &mut [u8], os: usize) {
    let (ka, kb, kc, kd) = ((8 - fx) * (8 - fy), fx * (8 - fy), (8 - fx) * fy, fx * fy);
    for j in 0..h {
        let o = &mut out[j * os..][..W];
        let r = &s[j * st..][..W + 1];
        if fx | fy == 0 {
            o.copy_from_slice(&r[..W]);
            continue;
        }
        let q = &s[(j + 1) * st..][..W + 1];
        let (a, b, c, d) = (&r[..W], &r[1..], &q[..W], &q[1..]);
        for i in 0..W {
            o[i] = ((ka * a[i] as u16 + kb * b[i] as u16 + kc * c[i] as u16 + kd * d[i] as u16 + 32) >> 6) as u8;
        }
    }
}

/// Media di due predizioni (passo 16).
pub fn average(out: &mut [u8], os: usize, t: &[[u8; 256]; 2], w: usize, h: usize) {
    fn go<const W: usize>(out: &mut [u8], os: usize, t: &[[u8; 256]; 2], h: usize) {
        for ((o, a), b) in out.chunks_mut(os).zip(t[0].chunks_exact(16)).zip(t[1].chunks_exact(16)).take(h) {
            for ((o, &a), &b) in o[..W].iter_mut().zip(&a[..W]).zip(&b[..W]) {
                *o = ((a as u16 + b as u16 + 1) >> 1) as u8;
            }
        }
    }
    match w {
        16 => go::<16>(out, os, t, h),
        8 => go::<8>(out, os, t, h),
        4 => go::<4>(out, os, t, h),
        _ => go::<2>(out, os, t, h),
    }
}

/// Due predizioni coi loro pesi: `k` = (peso, scarto), `lg` = log2 del denominatore.
pub fn weigh2(out: &mut [u8], os: usize, t: &[[u8; 256]; 2], w: usize, h: usize, lg: u32, k: [(i32, i32); 2]) {
    let [(w0, o0), (w1, o1)] = k;
    let off = (o0 + o1 + 1) >> 1;
    for ((o, a), b) in out.chunks_mut(os).zip(t[0].chunks_exact(16)).zip(t[1].chunks_exact(16)).take(h) {
        for ((o, &a), &b) in o[..w].iter_mut().zip(&a[..w]).zip(&b[..w]) {
            *o = clip(((a as i32 * w0 + b as i32 * w1 + (1 << lg)) >> (lg + 1)) + off);
        }
    }
}

/// Il peso di una predizione sola, sul posto.
pub fn weigh1(out: &mut [u8], os: usize, w: usize, h: usize, lg: u32, (k, off): (i32, i32)) {
    let half = if lg > 0 { 1 << (lg - 1) } else { 0 };
    for o in out.chunks_mut(os).take(h) {
        for o in &mut o[..w] {
            *o = clip(((*o as i32 * k + half) >> lg) + off);
        }
    }
}

/// Somma a 4×4 pixel il residuo dai suoi coefficienti.
pub fn add4(o: &mut [u8], st: usize, c: &[i32]) {
    let mut b = [0i32; 16];
    b.copy_from_slice(&c[..16]);
    if b[1..].iter().fold(0, |a, x| a | x) == 0 {
        b = [(b[0] + 32) >> 6; 16];
    } else {
        idct4(&mut b);
    }
    for (o, b) in o.chunks_mut(st).zip(b.chunks_exact(4)) {
        o[..4].iter_mut().zip(b).for_each(|(o, b)| *o = clip(*o as i32 + b));
    }
}

/// Come `add4`, 8×8.
pub fn add8(o: &mut [u8], st: usize, c: &[i32]) {
    let mut b = [0i32; 64];
    b.copy_from_slice(&c[..64]);
    if b[1..].iter().fold(0, |a, x| a | x) == 0 {
        b = [(b[0] + 32) >> 6; 64];
    } else {
        idct8(&mut b);
    }
    for (o, b) in o.chunks_mut(st).zip(b.chunks_exact(8)) {
        o[..8].iter_mut().zip(b).for_each(|(o, b)| *o = clip(*o as i32 + b));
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
                mc_luma(&pl, 5, 6, fx, fy, 16, 16, &mut o, 16);
                assert!(o.iter().all(|&v| v == 77), "{fx},{fy}");
            }
        }
        mc_chroma(&pl, -3, 40, 3, 5, 8, 8, &mut o, 8);
        assert!(o[..64].iter().all(|&v| v == 77));
    }
}
