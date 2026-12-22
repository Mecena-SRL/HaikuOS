//! Filtro di anello di VP9: bordi verticali e poi orizzontali di ogni superblocco, otto campioni alla volta.

use super::block::{n8, uv_tx, N4H, N4W, ZERO};
use super::{Pic, Seg};
use crate::edge::{horz, vert, Lim};
use core::sync::atomic::{AtomicUsize, Ordering::*};

/// Livello per segmento, riferimento e tipo di moto (0 fermo, 1 no), e soglie per ogni livello.
pub struct Levels {
    lut: [[[u8; 2]; 4]; 8],
    lim: [Lim; 64],
}

impl Levels {
    /// `delta`: correzioni per riferimento e per moto, se accese.
    pub(super) fn new(lvl: i32, sharp: i32, delta: Option<([i32; 4], [i32; 2])>, seg: &Seg) -> Levels {
        let lut = core::array::from_fn(|s| {
            let v = match seg.feat[s][1].filter(|_| seg.on) {
                Some(f) => if seg.abs { f } else { lvl + f }.clamp(0, 63),
                None => lvl,
            };
            core::array::from_fn(|rf| {
                core::array::from_fn(|m| {
                    let d = delta.map_or(0, |(r, k)| r[rf] + if rf > 0 { k[m] } else { 0 });
                    (v + d * (1 << (lvl >> 5))).clamp(0, 63) as u8
                })
            })
        });
        Levels { lut, lim: core::array::from_fn(|l| Lim::new(l as i16, sharp as i16, 2, l as i16 >> 4)) }
    }
}

/// Bordi di un'unità 8×8 del piano in una direzione: larghezza del filtro sul bordo e a metà (0 niente, 1: 4, 2: 8,
/// 3: 16 campioni).
#[derive(Clone, Copy, Default)]
struct Edge {
    lvl: u8,
    at: u8,
    mid: u8,
}

/// Filtra la riga di superblocchi `r`; prima di ogni superblocco aspetta che la riga sopra sia avanti di due.
pub fn row(p: &Pic, lv: &Levels, r: usize, done: &[AtomicUsize]) {
    let cols = p.h.mi_cols.div_ceil(8);
    for c in 0..cols {
        while r > 0 && done[r - 1].load(Acquire) < (c + 2).min(cols) {
            core::hint::spin_loop();
        }
        for ss in 0..2 {
            let e = edges(p, lv, r * 8, c * 8, ss);
            for pl in if ss == 0 { 0..1 } else { 1..3 } {
                paint(p, lv, pl, (c * 64) >> ss, (r * 64) >> ss, 8 >> ss, &e);
            }
        }
        done[r].store(c + 1, Release);
    }
}

/// Bordi del superblocco in (`row`, `col`), in unità da 8 pixel: `[verticali, orizzontali][riga][colonna]`.
fn edges(p: &Pic, lv: &Levels, row: usize, col: usize, ss: usize) -> [[[Edge; 8]; 8]; 2] {
    let (rows, cols) = (p.h.mi_rows, p.h.mi_cols);
    let mut e = [[[Edge::default(); 8]; 8]; 2];
    for i in 0..(8 >> ss).min((rows - row).div_ceil(1 << ss)) {
        for j in 0..(8 >> ss).min((cols - col).div_ceil(1 << ss)) {
            let (r, c) = (row + (i << ss), col + (j << ss));
            let m = p.mi.at(*p.own.at(r * cols + c) as usize);
            let lvl = lv.lut[m.seg as usize][m.rf[0] as usize][(m.rf[0] > 0 && m.mode != ZERO) as usize];
            if lvl == 0 {
                continue;
            }
            let sz = m.sz as usize;
            let tx = if ss == 1 { uv_tx(sz, m.tx) } else { m.tx as usize };
            let sb = if ss == 1 { sz.max(6) } else { sz };
            let step = (1usize << tx >> 1).max(1);
            let still = m.skip && m.rf[0] > 0;
            // `k`: posizione dell'unità nel superblocco; `u`: nel fotogramma, largo `all`; `b`: lato del blocco.
            let one = |k: usize, u: usize, all: usize, b: usize, half: bool| {
                let edge = u > 0 && (u % b == 0 || !still && k % step == 0);
                let wide = match tx {
                    // Ogni 32 pixel almeno 8 campioni; sull'ultima riga o colonna di croma mai 16.
                    0 => 1 + (k % 4 == 0) as u8,
                    1 => 2,
                    _ => 3 - (ss == 1 && u + 1 == all) as u8,
                };
                Edge { lvl, at: if edge { wide } else { 0 }, mid: (tx == 0 && !still && half) as u8 }
            };
            // L'unità di croma sul bordo di un fotogramma dispari è a metà: lì il bordo di mezzo è già fuori. libvpx sul
            // lato destro toglie anche quello orizzontale.
            let (hc, hr) = (ss == 0 || c + 1 < cols, ss == 0 || r + 1 < rows);
            e[0][i][j] = one(j, c, cols, n8(N4W[sb]), hc);
            e[1][i][j] = one(i, r, rows, n8(N4H[sb]), hc && hr);
        }
    }
    e
}

/// Applica i bordi al piano `pl`, col superblocco (largo `n` unità) che parte dal pixel (`x`, `y`).
fn paint(p: &Pic, lv: &Levels, pl: usize, x: usize, y: usize, n: usize, e: &[[[Edge; 8]; 8]; 2]) {
    let s = p.f.stride(pl);
    for (dir, e) in e.iter().enumerate() {
        for (i, e) in e.iter().take(n).enumerate() {
            for (j, e) in e.iter().take(n).enumerate() {
                let l = &lv.lim[e.lvl as usize & 63];
                let (px, py) = (x + j * 8, y + i * 8);
                for (k, w) in [(0, e.at), (4, e.mid)] {
                    if w == 0 {
                        continue;
                    }
                    // SAFETY: `area` controlla che gli otto campioni per parte che il filtro può toccare stiano nel piano.
                    unsafe {
                        let r = if w == 3 { 8 } else { 4 };
                        if dir == 0 {
                            vert(p.f.area(pl, px + k - r, py, 2 * r, 8).add(r), s, l, w);
                        } else {
                            horz(p.f.area(pl, px, py + k - r, 8, 2 * r).add(r * s), s, l, w);
                        }
                    }
                }
            }
        }
    }
}
