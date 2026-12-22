//! Trasformate inverse, predizione intra e compensazione del movimento di H.265.
use super::tab::DCT;

const DST: [[i32; 4]; 4] = [[29, 55, 74, 84], [74, 74, 0, -74], [84, -29, -74, 55], [55, -84, 74, -29]];

/// Trasformata inversa (DCT o DST 4×4) di un blocco n×n in ordine raster; il risultato
/// (residuo) sostituisce i coefficienti.
pub fn inverse_transform(c: &mut [i32], log2: u32, dst: bool) {
    let n = 1usize << log2;
    let step = 32usize >> log2;
    let mut tmp = [0i32; 1024];
    // limiti dei coefficienti non nulli
    let (mut maxx, mut maxy) = (0usize, 0usize);
    for y in 0..n {
        for x in 0..n {
            if c[y * n + x] != 0 {
                maxx = maxx.max(x + 1);
                maxy = maxy.max(y + 1);
            }
        }
    }
    let row = |j: usize| -> [i32; 32] {
        let mut r = [0i32; 32];
        for i in 0..n {
            r[i] = if dst { DST[j][i] } else { DCT[j * step][i] as i32 };
        }
        r
    };
    // colonne
    for x in 0..maxx {
        let mut acc = [0i32; 32];
        for j in 0..maxy {
            let v = c[j * n + x];
            if v == 0 {
                continue;
            }
            let r = row(j);
            for i in 0..n {
                acc[i] += r[i] * v;
            }
        }
        for i in 0..n {
            tmp[i * n + x] = ((acc[i] + 64) >> 7).clamp(-32768, 32767);
        }
    }
    // righe
    let mut basis = [[0i32; 32]; 32];
    for j in 0..maxx {
        basis[j] = row(j);
    }
    for y in 0..n {
        let mut acc = [0i32; 32];
        for j in 0..maxx {
            let v = tmp[y * n + j];
            if v == 0 {
                continue;
            }
            let r = &basis[j];
            for i in 0..n {
                acc[i] += r[i] * v;
            }
        }
        for i in 0..n {
            c[y * n + i] = (acc[i] + 2048) >> 12;
        }
    }
}

pub fn transform_skip(c: &mut [i32], n: usize) {
    for v in c[..n * n].iter_mut() {
        *v = ((*v << 7) + 2048) >> 12;
    }
}

const ANGLE: [i32; 35] = [0, 0, 32, 26, 21, 17, 13, 9, 5, 2, 0, -2, -5, -9, -13, -17, -21, -26, -32, -26, -21, -17, -13, -9, -5, -2, 0, 2, 5, 9, 13, 17, 21, 26, 32];
const INV_ANGLE: [i32; 15] = [-4096, -1638, -910, -630, -482, -390, -315, -256, -315, -390, -482, -630, -910, -1638, -4096];

/// Predizione intra di un blocco n×n. `left[0]`/`top[0]` sono l'angolo, `left[1+y]` = p[-1][y],
/// `top[1+x]` = p[x][-1]; entrambi con 2n+1 elementi, già sostituiti.
/// `filter`: abilita il filtro dei bordi (luma, n < 32).
pub fn intra_predict(out: &mut [u8], stride: usize, n: usize, mode: usize, left: &[i32], top: &[i32], edge: bool) {
    let log2 = n.trailing_zeros();
    match mode {
        0 => {
            for y in 0..n {
                for x in 0..n {
                    let v = ((n - 1 - x) as i32 * left[1 + y] + (x + 1) as i32 * top[1 + n] + (n - 1 - y) as i32 * top[1 + x] + (y + 1) as i32 * left[1 + n] + n as i32) >> (log2 + 1);
                    out[y * stride + x] = v as u8;
                }
            }
        }
        1 => {
            let mut s = n as i32;
            for i in 0..n {
                s += top[1 + i] + left[1 + i];
            }
            let dc = s >> (log2 + 1);
            for y in 0..n {
                for x in 0..n {
                    out[y * stride + x] = dc as u8;
                }
            }
            if edge && n < 32 {
                out[0] = ((left[1] + 2 * dc + top[1] + 2) >> 2) as u8;
                for x in 1..n {
                    out[x] = ((top[1 + x] + 3 * dc + 2) >> 2) as u8;
                }
                for y in 1..n {
                    out[y * stride] = ((left[1 + y] + 3 * dc + 2) >> 2) as u8;
                }
            }
        }
        _ => {
            let ang = ANGLE[mode];
            let vertical = mode >= 18;
            // lato principale e lato laterale
            let (main, side) = if vertical { (top, left) } else { (left, top) };
            let mut refb = [0i32; 3 * 32 + 2];
            let off = n; // refb[off + k] = ref[k], k da -n a 2n
            for x in 0..=n {
                refb[off + x] = main[x];
            }
            if ang < 0 {
                let last = (n as i32 * ang) >> 5;
                if last < -1 {
                    let inv = INV_ANGLE[mode - 11];
                    let mut x = last;
                    while x <= -1 {
                        let idx = (x * inv + 128) >> 8;
                        refb[(off as i32 + x) as usize] = side[idx as usize];
                        x += 1;
                    }
                }
            } else {
                for x in n + 1..=2 * n {
                    refb[off + x] = main[x];
                }
            }
            for j in 0..n {
                let idx = ((j as i32 + 1) * ang) >> 5;
                let fact = ((j as i32 + 1) * ang) & 31;
                for i in 0..n {
                    let a = refb[(off as i32 + i as i32 + idx + 1) as usize];
                    let v = if fact != 0 {
                        let b = refb[(off as i32 + i as i32 + idx + 2) as usize];
                        ((32 - fact) * a + fact * b + 16) >> 5
                    } else {
                        a
                    };
                    if vertical {
                        out[j * stride + i] = v as u8;
                    } else {
                        out[i * stride + j] = v as u8;
                    }
                }
            }
            if edge && n < 32 {
                if mode == 26 {
                    for y in 0..n {
                        out[y * stride] = (top[1] + ((left[1 + y] - left[0]) >> 1)).clamp(0, 255) as u8;
                    }
                } else if mode == 10 {
                    for x in 0..n {
                        out[x] = (left[1] + ((top[1 + x] - top[0]) >> 1)).clamp(0, 255) as u8;
                    }
                }
            }
        }
    }
}

pub const LUMA_F: [[i32; 8]; 4] = [[0, 0, 0, 64, 0, 0, 0, 0], [-1, 4, -10, 58, 17, -5, 1, 0], [-1, 4, -11, 40, 40, -11, 4, -1], [0, 1, -5, 17, 58, -10, 4, -1]];
pub const CHROMA_F: [[i32; 4]; 8] = [[0, 64, 0, 0], [-2, 58, 10, -2], [-4, 54, 16, -2], [-6, 46, 28, -4], [-4, 36, 36, -4], [-4, 28, 46, -6], [-2, 16, 54, -4], [-2, 10, 58, -2]];

/// Copia con replica dei bordi un blocco bw×bh (con margini) in `dst`.
fn fetch(p: &[u8], pw: usize, ph: usize, x0: i32, y0: i32, bw: usize, bh: usize, dst: &mut [u8]) {
    let inside = x0 >= 0 && y0 >= 0 && x0 as usize + bw <= pw && y0 as usize + bh <= ph;
    for r in 0..bh {
        let d = &mut dst[r * bw..(r + 1) * bw];
        if inside {
            let o = (y0 as usize + r) * pw + x0 as usize;
            d.copy_from_slice(&p[o..o + bw]);
        } else {
            let y = (y0 + r as i32).clamp(0, ph as i32 - 1) as usize;
            for (c, v) in d.iter_mut().enumerate() {
                let x = (x0 + c as i32).clamp(0, pw as i32 - 1) as usize;
                *v = p[y * pw + x];
            }
        }
    }
}

/// Memoria di lavoro della compensazione del movimento.
pub struct McScratch {
    pub tmp: alloc::vec::Vec<u8>,
    pub mid: alloc::vec::Vec<i16>,
}

impl McScratch {
    pub fn new() -> McScratch {
        McScratch { tmp: alloc::vec![0u8; 71 * 71], mid: alloc::vec![0i16; 71 * 64] }
    }
}

/// Compensazione del movimento a `taps` punti (8 luma / 4 croma). `x`,`y`: posizione intera;
/// `fx`,`fy`: frazioni; uscita a 14 bit con stride `bw`.
pub fn mc(sc: &mut McScratch, p: &[u8], pw: usize, ph: usize, x: i32, y: i32, fx: usize, fy: usize, bw: usize, bh: usize, luma: bool, out: &mut [i16]) {
    if luma {
        mc_t::<8>(sc, p, pw, ph, x, y, &LUMA_F[fx], &LUMA_F[fy], fx != 0, fy != 0, bw, bh, out)
    } else {
        mc_t::<4>(sc, p, pw, ph, x, y, &CHROMA_F[fx], &CHROMA_F[fy], fx != 0, fy != 0, bw, bh, out)
    }
}

#[allow(clippy::too_many_arguments)]
fn mc_t<const T: usize>(sc: &mut McScratch, p: &[u8], pw: usize, ph: usize, x: i32, y: i32, cx: &[i32; T], cy: &[i32; T], hx: bool, hy: bool, bw: usize, bh: usize, out: &mut [i16]) {
    let before = T / 2 - 1;
    let (tw, th) = (bw + T - 1, bh + T - 1);
    let tmp = &mut sc.tmp[..];
    fetch(p, pw, ph, x - before as i32, y - before as i32, tw, th, tmp);
    if !hx && !hy {
        for r in 0..bh {
            let src = &tmp[(r + before) * tw + before..(r + before) * tw + before + bw];
            for (o, &s) in out[r * bw..(r + 1) * bw].iter_mut().zip(src) {
                *o = (s as i16) << 6;
            }
        }
    } else if !hy {
        for r in 0..bh {
            let row = &tmp[(r + before) * tw..(r + before + 1) * tw];
            for c in 0..bw {
                let mut s = 0;
                for k in 0..T {
                    s += cx[k] * row[c + k] as i32;
                }
                out[r * bw + c] = s as i16;
            }
        }
    } else if !hx {
        for r in 0..bh {
            for c in 0..bw {
                let mut s = 0;
                for k in 0..T {
                    s += cy[k] * tmp[(r + k) * tw + c + before] as i32;
                }
                out[r * bw + c] = s as i16;
            }
        }
    } else {
        let mid = &mut sc.mid[..];
        for r in 0..th {
            let row = &tmp[r * tw..(r + 1) * tw];
            for c in 0..bw {
                let mut s = 0;
                for k in 0..T {
                    s += cx[k] * row[c + k] as i32;
                }
                mid[r * bw + c] = s as i16;
            }
        }
        for r in 0..bh {
            for c in 0..bw {
                let mut s = 0;
                for k in 0..T {
                    s += cy[k] * mid[(r + k) * bw + c] as i32;
                }
                out[r * bw + c] = (s >> 6) as i16;
            }
        }
    }
}

/// Predizione pesata. `w`: pesi/offset espliciti ((w0,o0),(w1,o1)) con `denom` (log2WD senza lo
/// shift di 14 bit), `None` = predizione standard.
pub fn weighted(dst: &mut [u8], stride: usize, bw: usize, bh: usize, a: &[i16], b: Option<&[i16]>, w: Option<(u32, [(i32, i32); 2])>) {
    match (b, w) {
        (None, None) => {
            for r in 0..bh {
                for c in 0..bw {
                    dst[r * stride + c] = ((a[r * bw + c] as i32 + 32) >> 6).clamp(0, 255) as u8;
                }
            }
        }
        (Some(b), None) => {
            for r in 0..bh {
                for c in 0..bw {
                    dst[r * stride + c] = ((a[r * bw + c] as i32 + b[r * bw + c] as i32 + 64) >> 7).clamp(0, 255) as u8;
                }
            }
        }
        (None, Some((denom, ws))) => {
            let log2wd = denom + 6;
            let (w0, o0) = ws[0];
            for r in 0..bh {
                for c in 0..bw {
                    let p = a[r * bw + c] as i32;
                    let v = if log2wd >= 1 { ((p * w0 + (1 << (log2wd - 1))) >> log2wd) + o0 } else { p * w0 + o0 };
                    dst[r * stride + c] = v.clamp(0, 255) as u8;
                }
            }
        }
        (Some(b), Some((denom, ws))) => {
            let log2wd = denom + 6;
            let ((w0, o0), (w1, o1)) = (ws[0], ws[1]);
            for r in 0..bh {
                for c in 0..bw {
                    let v = (a[r * bw + c] as i32 * w0 + b[r * bw + c] as i32 * w1 + ((o0 + o1 + 1) << log2wd)) >> (log2wd + 1);
                    dst[r * stride + c] = v.clamp(0, 255) as u8;
                }
            }
        }
    }
}
