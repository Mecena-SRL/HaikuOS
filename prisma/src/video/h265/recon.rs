//! Dalle righe lette (`slice`) ai pixel, una riga di CTB per processore, mentre un altro legge ancora le righe dopo.
//!
//! La predizione dal moto legge solo immagini finite, quindi le righe non si aspettano. Un blocco intra legge invece
//! i pixel della riga sopra: li trova in `lines`, e aspetta che siano scritti (vedi [`Wave`]).
use super::dsp::{self, Border, Plane, Scratch};
use super::frame::*;
use super::pic::Pic;
use super::syntax::SliceType;
use crate::video::h264::recon::Wave;
use alloc::vec::Vec;
use hvideo::Hand;

const LEVEL_SCALE: [i64; 6] = [40, 45, 51, 57, 64, 72];

/// I pixel di una riga di CTB nei tre piani, e la memoria di lavoro di chi la fa.
pub struct Band<'a> {
    pub r: usize,
    pub p: [&'a mut [u8]; 3],
    pub s: &'a mut Scratch,
}

/// L'immagine divisa in righe di CTB.
pub fn bands<'a>(g: &Geo, pic: &'a mut Pic, scratch: &'a mut Vec<Scratch>) -> Vec<Band<'a>> {
    while scratch.len() < g.ch {
        scratch.push(Scratch::new());
    }
    let (n, c) = (g.w << g.sh, (g.w / 2) << (g.sh - 1));
    let planes = pic.y.chunks_mut(n).zip(pic.u.chunks_mut(c)).zip(pic.v.chunks_mut(c));
    planes.zip(scratch).enumerate().map(|(r, (((y, u), v), s))| Band { r, p: [y, u, v], s }).collect()
}

/// Ciò che le righe leggono: qui si ricostruiscono, in `filter` si filtrano.
pub struct View<'a> {
    pub g: &'a Geo,
    pub rows: &'a [Hand<Row>],
    pub slices: &'a [SliceInfo],
    /// L'ultima linea di ogni riga, prima dei filtri: `w` byte di luma e `w / 2` per ogni croma.
    pub lines: &'a Wave,
    /// Le ultime linee di ogni riga (quattro di luma, due per croma), che finisce di filtrare la riga sotto.
    pub edges: &'a Wave,
    /// La prima linea di ogni riga dopo il filtro anti-blocchi, come in `lines`.
    pub tops: &'a Wave,
    /// Da qui si copiano i CTB mai arrivati.
    pub last: Option<&'a Pic>,
}

impl View<'_> {
    pub fn recon(&self, b: &mut Band) {
        let _g = self.lines.guard(b.r);
        let g = self.g;
        let row = self.rows[b.r].wait();
        for cx in 0..g.cw {
            if row.slice[cx] < 0 {
                self.lost(cx, b);
            } else {
                let si = &self.slices[row.slice[cx] as usize];
                for op in &row.ops[row.span[cx].0 as usize..row.span[cx].1 as usize] {
                    match *op {
                        Op::Inter { x, y, w, h } => self.inter(row, si, b, x as usize, y as usize, w as usize, h as usize),
                        Op::Block { c, log2, mode, qp, how, x, y, n, at } => {
                            let (c, x, y) = (c as usize, x as usize, y as usize);
                            if mode != NO_PRED {
                                self.intra(b, c, x, y, 1 << log2, mode as usize);
                            }
                            if n > 0 {
                                self.residual(b, c, x, y, log2 as u32, mode != NO_PRED, qp as usize, how, &row.coef[at as usize..][..n as usize]);
                            }
                        }
                        Op::Pcm { x, y, log2, at } => {
                            let mut d = row.coef[at as usize..].iter();
                            for (c, p) in b.p.iter_mut().enumerate() {
                                let s = (c > 0) as usize;
                                let (w, n) = (g.w >> s, 1usize << log2 >> s);
                                for l in p[(y as usize >> s) * w + (x as usize >> s)..].chunks_mut(w).take(n) {
                                    l[..n].iter_mut().zip(&mut d).for_each(|(o, d)| *o = d.1 as u8);
                                }
                            }
                        }
                    }
                }
            }
            if b.r + 1 < g.ch {
                for c in 0..3 {
                    let s = (c > 0) as usize;
                    let (w, n) = (g.w >> s, 1 << g.sh >> s);
                    let l = &b.p[c][(n - 1) * w..][..w];
                    self.lines.put(b.r, line_at(g.w, c) + cx * n, &l[cx * n..((cx + 1) * n).min(w)]);
                }
                self.lines.step(b.r, cx + 1);
            }
        }
    }

    /// Un CTB mai arrivato: quello del riferimento più vicino, se c'è.
    fn lost(&self, cx: usize, b: &mut Band) {
        for (c, p) in b.p.iter_mut().enumerate() {
            let s = (c > 0) as usize;
            let (w, n) = (self.g.w >> s, 1usize << self.g.sh >> s);
            let (x0, x1) = (cx * n, ((cx + 1) * n).min(w));
            for (j, d) in p.chunks_mut(w).enumerate() {
                match self.last {
                    Some(l) => d[x0..x1].copy_from_slice(&l.plane(c).0[(b.r * n + j) * w..][x0..x1]),
                    None => d[x0..x1].fill(128),
                }
            }
        }
    }

    // ------------------------------------------------------------ moto

    #[allow(clippy::too_many_arguments)]
    fn inter(&self, row: &Row, si: &SliceInfo, b: &mut Band, x: usize, y: usize, w: usize, h: usize) {
        let g = self.g;
        let mf = &row.mvf[(y >> 2) * g.w4 + (x >> 2)];
        let on = match si.hdr.kind {
            SliceType::P => g.pps.weighted_pred,
            _ => g.pps.weighted_bipred,
        };
        let weights = si.hdr.weights.as_ref().filter(|_| on);
        for c in 0..3 {
            let s = (c > 0) as usize;
            let (x, y, w, h, stride) = (x >> s, y >> s, w >> s, h >> s, g.w >> s);
            let dst = &mut b.p[c][y * stride + x..];
            let mut lists = [0; 2];
            let mut used = 0;
            for l in 0..2 {
                let Some(r) = usize::try_from(mf.ri[l]).ok().and_then(|i| si.refs[l].get(i)) else { continue };
                let (d, pw, ph) = r.pic.plane(c);
                let bits = 2 + s as u32;
                let (mx, my, m) = (mf.mv[l].x as i32, mf.mv[l].y as i32, (1 << bits) - 1);
                let at = [x as i32 + (mx >> bits), ((b.r << g.sh >> s) + y) as i32 + (my >> bits)];
                dsp::mc(b.s, used, Plane { d, w: pw, h: ph }, c == 0, at[0], at[1], (mx & m) as usize, (my & m) as usize, w, h);
                lists[used] = l;
                used += 1;
            }
            let wt = weights.map(|p| {
                let denom = if c == 0 { p.luma_denom } else { p.chroma_denom };
                (denom, lists.map(|l| p.w[l].get(mf.ri[l].max(0) as usize).map_or((1 << denom, 0), |e| e[c])))
            });
            match used {
                1 => dsp::weighted(dst, stride, w, h, &b.s.pred[0], None, wt),
                2 => dsp::weighted(dst, stride, w, h, &b.s.pred[0], Some(&b.s.pred[1]), wt),
                _ => {}
            }
        }
    }

    // ------------------------------------------------------------ residui

    #[allow(clippy::too_many_arguments)]
    fn residual(&self, b: &mut Band, c: usize, x: usize, y: usize, log2: u32, intra: bool, qp: usize, how: How, levels: &[(u16, i16)]) {
        let n = 1usize << log2;
        let Scratch { coef, tmp, .. } = &mut *b.s;
        let d = &mut coef[..n * n];
        d.fill(0);
        if how == How::Bypass {
            levels.iter().for_each(|&(p, v)| d[p as usize] = v);
        } else {
            let sps = &self.g.sps;
            let lists = if sps.scaling_enabled { self.g.pps.scaling.as_ref().or(sps.scaling.as_ref()) } else { None };
            let m = lists.map(|s| &s.m[log2 as usize - 2][if intra { c } else { 3 + c }][..]);
            let (scale, sh) = (LEVEL_SCALE[qp % 6] << (qp / 6), log2 + 3);
            let (mut maxx, mut maxy) = (0, 0);
            for &(p, v) in levels {
                let p = p as usize;
                let k = m.map_or(16, |m| m[p] as i64);
                d[p] = ((v as i64 * k * scale + (1 << (sh - 1))) >> sh).clamp(-32768, 32767) as i16;
                maxx = maxx.max((p & (n - 1)) + 1);
                maxy = maxy.max((p >> log2) + 1);
            }
            match how {
                How::Dst => dsp::inverse_dst(d),
                How::Skip => dsp::transform_skip(d),
                _ => dsp::inverse_transform(d, tmp, log2, maxx, maxy),
            }
        }
        let stride = self.g.w >> (c > 0) as usize;
        dsp::add(&mut b.p[c][y * stride + x..], stride, d, n);
    }

    // ------------------------------------------------------------ intra

    fn intra(&self, b: &mut Band, c: usize, x: usize, y: usize, n: usize, mode: usize) {
        let g = self.g;
        let s = (c > 0) as usize;
        let (w, h) = (g.w >> s, b.p[c].len() / (g.w >> s));
        let top0 = b.r << g.sh;
        // Il blocco (e i vicini) in pixel di luma dell'immagine.
        let (lx, ly) = (x << s, top0 + (y << s));
        let slice = |cx: usize, cy: usize| self.rows[cy].wait().slice[cx];
        let ok = |dx: i32, dy: i32| g.avail(lx, ly, lx as i32 + (dx << s), ly as i32 + (dy << s), slice);
        let m = n as i32;
        // I vicini in fila: da sotto a sinistra su fino all'angolo, poi verso destra. Ogni tratto è tutto
        // disponibile o tutto no, perché l'ordine z è lo stesso per un quadrato di lato `n`.
        let mut line = [128u8; 129];
        let over = [if x > 0 { ok(-1, -1) } else { false }, ok(0, -1), ok(m, -1)];
        let left = [ok(-1, 0), ok(-1, m)];
        let above = |b: &Band, x0: usize, o: &mut [u8]| {
            if y > 0 {
                o.copy_from_slice(&b.p[c][(y - 1) * w + x0..][..o.len()]);
            } else {
                self.lines.get(b.r - 1, line_at(g.w, c) + x0, o);
            }
        };
        if y == 0 && over != [false; 3] {
            self.lines.wait(b.r - 1, ((lx >> g.sh) + 2).min(g.cw));
        }
        let cip = g.pps.constrained_intra;
        // Fin dove `line` è riempita, e se finora c'è almeno un vicino vero.
        let mut any = false;
        let mut put = |line: &mut [u8; 129], a: usize, e: usize, on: bool| {
            if on && !any {
                let v = line[a];
                line[..a].fill(v);
                any = true;
            } else if !on && any {
                let v = line[a - 1];
                line[a..e].fill(v);
            }
        };
        // (inizio, fine, disponibile) dei cinque tratti, tagliati sull'immagine.
        let below = (h - y - n).min(n);
        let right = (w - x - n).min(n);
        let runs = [(n - below, n, left[1]), (n, 2 * n, left[0]), (2 * n, 2 * n + 1, over[0]), (2 * n + 1, 3 * n + 1, over[1]), (3 * n + 1, 3 * n + 1 + right, over[2])];
        if below < n {
            put(&mut line, 0, n - below, false);
        }
        for (a, e, on) in runs {
            if a == e {
                continue;
            }
            if on {
                if e <= 2 * n {
                    // `line[i]` è il pixel a sinistra nella riga y + 2n - 1 - i.
                    let col = b.p[c][(y + 2 * n - e) * w + x - 1..].iter().step_by(w);
                    line[a..e].iter_mut().rev().zip(col).for_each(|(o, v)| *o = *v);
                } else if a == 2 * n {
                    above(b, x - 1, &mut line[a..e]);
                } else {
                    above(b, x + a - 2 * n - 1, &mut line[a..e]);
                }
            }
            if !cip || !on {
                put(&mut line, a, e, on);
                continue;
            }
            // Con la predizione intra ristretta contano solo i vicini intra: si guarda blocco per blocco.
            let u = 4 >> s;
            for a in (a..e).step_by(u) {
                let (px, py) = if a < 2 * n { (lx - 1, ly + ((2 * n - 1 - a) << s)) } else if a == 2 * n { (lx - 1, ly - 1) } else { (lx + ((a - 2 * n - 1) << s), ly - 1) };
                let on = self.rows[py >> g.sh].wait().flags[g.i4(px, py)] & F_INTRA != 0;
                put(&mut line, a, (a + u).min(e), on);
            }
        }
        if right < n {
            put(&mut line, 3 * n + 1 + right, 4 * n + 1, false);
        }
        if !any {
            line = [128; 129];
        }
        let mut left: Border = [0; 65];
        let mut top: Border = [0; 65];
        left[..=2 * n].iter_mut().zip(line[..=2 * n].iter().rev()).for_each(|(o, v)| *o = *v);
        top[..=2 * n].copy_from_slice(&line[2 * n..=4 * n]);
        if c == 0 && mode != 1 && n != 4 {
            let dist = mode.abs_diff(26).min(mode.abs_diff(10));
            if dist > [7, 1, 0][n.trailing_zeros() as usize - 3] {
                dsp::smooth(&mut left, &mut top, n, g.sps.strong_intra);
            }
        }
        dsp::intra_predict(&mut b.p[c][y * w + x..], w, n, mode, &left, &top, c == 0);
    }
}

/// Dove comincia il piano `c` in una linea di `Wave` che tiene luma e croma di fila.
pub fn line_at(w: usize, c: usize) -> usize {
    [0, w, w + w / 2][c]
}
