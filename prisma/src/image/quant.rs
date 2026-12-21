//! Quantizzazione colore: median cut pesato su istogramma 5:5:5, mappatura al colore
//! più vicino con cache e retinatura Floyd–Steinberg opzionale.
use alloc::{vec, vec::Vec};

/// Bin dell'istogramma: conteggio e somme per canale.
#[derive(Clone, Copy, Default)]
struct Bin {
    n: u32,
    s: [u64; 3],
}

/// Palette di al più `max` colori (opachi) per i pixel con alfa ≥ 128.
pub fn median_cut(px: &[u32], max: usize) -> Vec<u32> {
    let mut hist = vec![Bin::default(); 1 << 15];
    for &p in px.iter().filter(|&&p| p >> 24 >= 128) {
        let (r, g, b) = ((p >> 16) & 255, (p >> 8) & 255, p & 255);
        let h = &mut hist[((r >> 3) << 10 | (g >> 3) << 5 | b >> 3) as usize];
        h.n += 1;
        h.s[0] += r as u64;
        h.s[1] += g as u64;
        h.s[2] += b as u64;
    }
    let comp = |i: u16, c: usize| (i >> (10 - 5 * c)) & 31;
    let mut boxes: Vec<Vec<u16>> = vec![(0..1u32 << 15).filter(|&i| hist[i as usize].n > 0).map(|i| i as u16).collect()];
    if boxes[0].is_empty() {
        return Vec::new();
    }
    // (canale più esteso, estensione) di un box
    let span = |b: &[u16]| {
        (0..3)
            .map(|c| {
                let (lo, hi) = b.iter().fold((31, 0), |(lo, hi), &i| (comp(i, c).min(lo), comp(i, c).max(hi)));
                (c, hi - lo)
            })
            .max_by_key(|&(_, s)| s)
            .unwrap()
    };
    while boxes.len() < max {
        // divide il box con maggior peso × estensione
        let pick = boxes
            .iter()
            .enumerate()
            .filter(|(_, b)| b.len() > 1)
            .max_by_key(|(_, b)| span(b).1 as u64 * b.iter().map(|&i| hist[i as usize].n as u64).sum::<u64>());
        let Some((k, _)) = pick else { break };
        let mut b = core::mem::take(&mut boxes[k]);
        let (c, _) = span(&b);
        b.sort_unstable_by_key(|&i| comp(i, c));
        let total: u64 = b.iter().map(|&i| hist[i as usize].n as u64).sum();
        let (mut acc, mut cut) = (0u64, 1);
        for (j, &i) in b.iter().enumerate() {
            acc += hist[i as usize].n as u64;
            if acc * 2 >= total {
                cut = (j + 1).clamp(1, b.len() - 1);
                break;
            }
        }
        let hi = b.split_off(cut);
        boxes[k] = b;
        boxes.push(hi);
    }
    boxes
        .iter()
        .map(|b| {
            let (n, s) = b.iter().fold((0u64, [0u64; 3]), |(n, s), &i| {
                let h = &hist[i as usize];
                (n + h.n as u64, [s[0] + h.s[0], s[1] + h.s[1], s[2] + h.s[2]])
            });
            0xFF00_0000 | ((s[0] / n) as u32) << 16 | ((s[1] / n) as u32) << 8 | (s[2] / n) as u32
        })
        .collect()
}

#[inline]
fn dist(p: [i32; 3], c: u32) -> i32 {
    let (dr, dg, db) = (p[0] - ((c >> 16) & 255) as i32, p[1] - ((c >> 8) & 255) as i32, p[2] - (c & 255) as i32);
    2 * dr * dr + 4 * dg * dg + 3 * db * db
}

/// Indice del colore di `pal` più vicino a `p`.
pub fn nearest(pal: &[u32], p: [i32; 3]) -> u8 {
    let mut best = (i32::MAX, 0);
    for (i, &c) in pal.iter().enumerate() {
        let d = dist(p, c);
        if d < best.0 {
            best = (d, i);
        }
    }
    best.1 as u8
}

/// Mappa i pixel sulla palette. I pixel con alfa < 128 diventano `transp` se dato.
pub fn remap(px: &[u32], w: usize, pal: &[u32], transp: Option<u8>, dither: bool) -> Vec<u8> {
    // cache: voce = rgb << 8 | indice, inizializzata col nero già risolto. Esatta
    // senza retinatura; con la retinatura basta il centro della cella 6:6:6.
    let mut cache = vec![nearest(pal, [0; 3]) as u32; 1 << 18];
    let mut look = |p: [i32; 3]| {
        let p = if dither { p.map(|v| v & !3 | 2) } else { p };
        let rgb = (p[0] << 16 | p[1] << 8 | p[2]) as u32;
        let k = ((p[0] >> 2) << 12 | (p[1] >> 2) << 6 | p[2] >> 2) as usize;
        if cache[k] >> 8 != rgb {
            cache[k] = rgb << 8 | nearest(pal, p) as u32;
        }
        cache[k] as u8
    };
    let mut out = vec![0u8; px.len()];
    // errori della riga corrente e della successiva, con un margine per lato
    let mut e0 = vec![[0i32; 3]; w + 2];
    let mut e1 = vec![[0i32; 3]; w + 2];
    for (y, row) in px.chunks(w.max(1)).enumerate() {
        for (x, &p) in row.iter().enumerate() {
            let o = y * w + x;
            if p >> 24 < 128 {
                if let Some(t) = transp {
                    out[o] = t;
                    continue;
                }
            }
            let c = [((p >> 16) & 255) as i32, ((p >> 8) & 255) as i32, (p & 255) as i32];
            if !dither {
                out[o] = look(c);
                continue;
            }
            let e = e0[x + 1];
            let v = [0, 1, 2].map(|k| (c[k] + e[k] / 16).clamp(0, 255));
            let i = look(v);
            out[o] = i;
            let q = pal[i as usize];
            let err = [v[0] - ((q >> 16) & 255) as i32, v[1] - ((q >> 8) & 255) as i32, v[2] - (q & 255) as i32];
            for k in 0..3 {
                e0[x + 2][k] += err[k] * 7;
                e1[x][k] += err[k] * 3;
                e1[x + 1][k] += err[k] * 5;
                e1[x + 2][k] += err[k];
            }
        }
        core::mem::swap(&mut e0, &mut e1);
        e1.iter_mut().for_each(|e| *e = [0; 3]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::testutil::pattern;

    #[test]
    fn few_colors_exact() {
        let px: Vec<u32> = (0..100).map(|i| [0xFFFF_0000, 0xFF00_FF00, 0xFF00_00FF][i % 3]).collect();
        let mut pal = median_cut(&px, 16);
        pal.sort();
        assert_eq!(pal, [0xFF00_00FF, 0xFF00_FF00, 0xFFFF_0000]);
        let idx = remap(&px, 10, &pal, None, true);
        assert!(idx.iter().zip(&px).all(|(&i, &p)| pal[i as usize] == p));
    }

    #[test]
    fn photo_error_small() {
        let img = pattern(64, 64, false);
        let pal = median_cut(&img.px, 256);
        assert!(pal.len() <= 256);
        let idx = remap(&img.px, 64, &pal, None, false);
        let err: u64 = idx
            .iter()
            .zip(&img.px)
            .map(|(&i, &p)| {
                let q = pal[i as usize];
                (0..3).map(|s| ((p >> (s * 8)) & 255).abs_diff((q >> (s * 8)) & 255) as u64).sum::<u64>()
            })
            .sum();
        assert!(err / (64 * 64 * 3) < 6, "{}", err / (64 * 64 * 3));
    }
}
