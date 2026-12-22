//! Filtri in-loop di H.265, una riga di CTB per volta: anti-blocchi e SAO.
//!
//! La norma filtra prima tutti i bordi verticali dell'immagine e poi quelli orizzontali. I bordi distano almeno 8
//! pixel e ognuno ne cambia al massimo 3 per lato, quindi dentro ogni gruppo l'ordine non conta: una riga aspetta
//! solo che quella sopra abbia finito i bordi verticali, ne riceve le ultime linee in `edges` e filtra il bordo in
//! comune. Alla fine `finish` le rimette al loro posto e applica il SAO, che legge solo linee già filtrate.
use super::frame::*;
use super::pic::MvField;
use super::recon::{line_at, Band, View};
use super::slice::qp_chroma;
use super::tab::{BETA, TC};
use alloc::vec::Vec;

fn mv_far(a: super::pic::Mv, b: super::pic::Mv) -> bool {
    (a.x as i32 - b.x as i32).abs() >= 4 || (a.y as i32 - b.y as i32).abs() >= 4
}

fn motion_bs(p: &MvField, q: &MvField) -> u8 {
    let np = (p.ri[0] >= 0) as u8 + (p.ri[1] >= 0) as u8;
    let nq = (q.ri[0] >= 0) as u8 + (q.ri[1] >= 0) as u8;
    if np != nq {
        return 1;
    }
    if np == 1 {
        let lp = if p.ri[0] >= 0 { 0 } else { 1 };
        let lq = if q.ri[0] >= 0 { 0 } else { 1 };
        if p.rpoc[lp] != q.rpoc[lq] {
            return 1;
        }
        return mv_far(p.mv[lp], q.mv[lq]) as u8;
    }
    // due vettori
    let (p0, p1, q0, q1) = (p.rpoc[0], p.rpoc[1], q.rpoc[0], q.rpoc[1]);
    if !((p0 == q0 && p1 == q1) || (p0 == q1 && p1 == q0)) {
        return 1;
    }
    if p0 != p1 {
        if p0 == q0 {
            (mv_far(p.mv[0], q.mv[0]) || mv_far(p.mv[1], q.mv[1])) as u8
        } else {
            (mv_far(p.mv[0], q.mv[1]) || mv_far(p.mv[1], q.mv[0])) as u8
        }
    } else {
        ((mv_far(p.mv[0], q.mv[0]) || mv_far(p.mv[1], q.mv[1])) && (mv_far(p.mv[0], q.mv[1]) || mv_far(p.mv[1], q.mv[0]))) as u8
    }
}

/// Le linee attorno a un bordo, dal lato p al lato q: `l[k][i]` è il pixel `k` della linea `i`.
type Lines<const L: usize, const N: usize> = [[i16; N]; L];

/// Filtra quattro linee di luma (p3…p0, q0…q3); `keep` = lati da non toccare. Falso se non cambia niente.
fn luma(l: &mut Lines<8, 4>, beta: i16, tc: i16, keep: [bool; 2]) -> bool {
    let [p3, p2, p1, p0, q0, q1, q2, q3] = *l;
    let bend = |a: &[i16; 4], b: &[i16; 4], c: &[i16; 4], i: usize| (a[i] - 2 * b[i] + c[i]).abs();
    let (dp0, dp3, dq0, dq3) = (bend(&p2, &p1, &p0, 0), bend(&p2, &p1, &p0, 3), bend(&q2, &q1, &q0, 0), bend(&q2, &q1, &q0, 3));
    if dp0 + dq0 + dp3 + dq3 >= beta {
        return false;
    }
    let flat = |i: usize, d: i16| 2 * d < beta >> 2 && (p3[i] - p0[i]).abs() + (q0[i] - q3[i]).abs() < beta >> 3 && (p0[i] - q0[i]).abs() < (5 * tc + 1) >> 1;
    if flat(0, dp0 + dq0) && flat(3, dp3 + dq3) {
        // Un lato: dal bordo verso l'interno a0…a3, dall'altra parte b0 e b1.
        let side = |[a0, a1, a2, a3]: [&[i16; 4]; 4], b0: &[i16; 4], b1: &[i16; 4]| -> [[i16; 4]; 3] {
            let near = |v: i16, a: i16| v.max(a - 2 * tc).min(a + 2 * tc).clamp(0, 255);
            [
                core::array::from_fn(|i| near((a2[i] + 2 * a1[i] + 2 * a0[i] + 2 * b0[i] + b1[i] + 4) >> 3, a0[i])),
                core::array::from_fn(|i| near((a2[i] + a1[i] + a0[i] + b0[i] + 2) >> 2, a1[i])),
                core::array::from_fn(|i| near((2 * a3[i] + 3 * a2[i] + a1[i] + a0[i] + b0[i] + 4) >> 3, a2[i])),
            ]
        };
        if !keep[0] {
            [l[3], l[2], l[1]] = side([&p0, &p1, &p2, &p3], &q0, &q1);
        }
        if !keep[1] {
            [l[4], l[5], l[6]] = side([&q0, &q1, &q2, &q3], &p0, &p1);
        }
        return true;
    }
    let lim = (beta + (beta >> 1)) >> 3;
    let (dep, deq) = (dp0 + dp3 < lim, dq0 + dq3 < lim);
    let half = tc >> 1;
    for i in 0..4 {
        let d = (9 * (q0[i] - p0[i]) - 3 * (q1[i] - p1[i]) + 8) >> 4;
        if d.abs() >= tc * 10 {
            continue;
        }
        let d = d.max(-tc).min(tc);
        if !keep[0] {
            l[3][i] = (p0[i] + d).clamp(0, 255);
            if dep {
                l[2][i] = (p1[i] + ((((p2[i] + p0[i] + 1) >> 1) - p1[i] + d) >> 1).max(-half).min(half)).clamp(0, 255);
            }
        }
        if !keep[1] {
            l[4][i] = (q0[i] - d).clamp(0, 255);
            if deq {
                l[5][i] = (q1[i] + ((((q2[i] + q0[i] + 1) >> 1) - q1[i] - d) >> 1).max(-half).min(half)).clamp(0, 255);
            }
        }
    }
    true
}

/// Filtra due linee di croma (p1, p0, q0, q1).
fn chroma(l: &mut Lines<4, 2>, tc: i16, keep: [bool; 2]) -> bool {
    let [p1, p0, q0, q1] = *l;
    for i in 0..2 {
        let d = ((((q0[i] - p0[i]) << 2) + p1[i] - q1[i] + 4) >> 3).max(-tc).min(tc);
        if !keep[0] {
            l[1][i] = (p0[i] + d).clamp(0, 255);
        }
        if !keep[1] {
            l[2][i] = (q0[i] - d).clamp(0, 255);
        }
    }
    true
}

/// Bordo verticale: `b` comincia `L / 2` pixel prima.
fn upright<const L: usize, const N: usize>(b: &mut [u8], st: usize, f: impl FnOnce(&mut Lines<L, N>) -> bool) {
    let mut l = [[0i16; N]; L];
    for (i, r) in b.chunks(st).take(N).enumerate() {
        l.iter_mut().zip(&r[..L]).for_each(|(l, &v)| l[i] = v as i16);
    }
    if f(&mut l) {
        for (i, r) in b.chunks_mut(st).take(N).enumerate() {
            l.iter().zip(&mut r[..L]).for_each(|(l, v)| *v = l[i] as u8);
        }
    }
}

/// Bordo orizzontale: `p` e `q` cominciano dalla prima delle `L / 2` linee sopra e sotto.
fn flat<const L: usize, const N: usize>(p: &mut [u8], q: &mut [u8], st: usize, f: impl FnOnce(&mut Lines<L, N>) -> bool) {
    let mut l = [[0i16; N]; L];
    let (a, b) = l.split_at_mut(L / 2);
    for (l, s) in a.iter_mut().zip(p.chunks(st)).chain(b.iter_mut().zip(q.chunks(st))) {
        l.iter_mut().zip(&s[..N]).for_each(|(l, &v)| *l = v as i16);
    }
    if f(&mut l) {
        let (a, b) = l.split_at(L / 2);
        for (l, s) in a.iter().zip(p.chunks_mut(st)).chain(b.iter().zip(q.chunks_mut(st))) {
            s[..N].iter_mut().zip(l).for_each(|(s, &v)| *s = v as u8);
        }
    }
}

/// Un bordo da filtrare: soglie della luma, `tc` delle due croma se tocca anche a loro, lati da non toccare.
struct Edge {
    beta: i16,
    tc: i16,
    chroma: Option<[i16; 2]>,
    keep: [bool; 2],
}

impl View<'_> {
    /// Il bordo fra il blocco 4×4 `q` di `row` e il vicino `p` di `prow`; `tu` = è anche un bordo di trasformata.
    fn edge(&self, (prow, p, pc): (&Row, usize, usize), (row, q, qc): (&Row, usize, usize), tu: bool, tiles: bool) -> Option<Edge> {
        let (sp, sq) = (prow.slice[pc], row.slice[qc]);
        if sp < 0 || sq < 0 {
            return None;
        }
        let h = &self.slices[sq as usize].hdr;
        if h.deblock_disabled || (sp != sq && !h.lf_across_slices) || (tiles && !self.g.pps.lf_across_tiles) {
            return None;
        }
        let (fp, fq) = (prow.flags[p], row.flags[q]);
        let strong = (fp | fq) & F_INTRA != 0;
        if !strong && !(tu && (fp | fq) & F_NZ != 0) && motion_bs(&prow.mvf[p], &row.mvf[q]) == 0 {
            return None;
        }
        let qp = (row.qp[q] as i32 + prow.qp[p] as i32 + 1) >> 1;
        let tc = |qp: i32| TC[(qp + h.tc_off).clamp(0, 53) as usize] as i16;
        let pps = &self.g.pps;
        Some(Edge {
            beta: BETA[(qp + h.beta_off).clamp(0, 51) as usize] as i16,
            tc: tc(qp + 2 * strong as i32),
            chroma: strong.then(|| [pps.cb_off, pps.cr_off].map(|o| tc(qp_chroma(qp + o) + 2))),
            keep: [fp & F_NOFILT != 0, fq & F_NOFILT != 0],
        })
    }

    /// Filtra una riga appena ricostruita.
    pub fn deblock(&self, b: &mut Band) {
        let _g = self.edges.guard(b.r);
        let (g, r) = (self.g, b.r);
        let (w, cw, w4, h) = (g.w, g.w / 2, g.w4, b.p[0].len() / g.w);
        let row = self.rows[r].wait();
        let ctb = |x4: usize| x4 >> (g.sh - 2);
        // bordi verticali
        for (j, e) in row.edges.chunks_exact(w4).take(h / 4).enumerate() {
            for x4 in (2..w4).step_by(2) {
                if e[x4] & (E_TU_V | E_PU_V) == 0 {
                    continue;
                }
                let (i, pc, qc) = (j * w4 + x4, ctb(x4 - 1), ctb(x4));
                let tiles = pc != qc && g.tile[r * g.cw + pc] != g.tile[r * g.cw + qc];
                let Some(d) = self.edge((row, i - 1, pc), (row, i, qc), e[x4] & E_TU_V != 0, tiles) else { continue };
                upright::<8, 4>(&mut b.p[0][j * 4 * w + x4 * 4 - 4..], w, |l| luma(l, d.beta, d.tc, d.keep));
                if let Some(tc) = d.chroma.filter(|_| x4 % 4 == 0) {
                    for k in 0..2 {
                        upright::<4, 2>(&mut b.p[1 + k][j * 2 * cw + x4 * 2 - 2..], cw, |l| chroma(l, tc[k], d.keep));
                    }
                }
            }
        }
        // Le ultime linee le finisce la riga sotto.
        if r + 1 < g.ch {
            self.edges.put(r, 0, &b.p[0][(h - 4) * w..]);
            for k in 0..2 {
                self.edges.put(r, 4 * w + k * w, &b.p[1 + k][(h / 2 - 2) * cw..]);
            }
            self.edges.step(r, 1);
        }
        // bordi orizzontali
        let up = &mut b.s.up;
        if r > 0 {
            up.resize(6 * w, 0);
            self.edges.wait(r - 1, 1);
            self.edges.get(r - 1, 0, up);
        }
        for j in (0..h / 4).step_by(2).skip((r == 0) as usize) {
            let (prow, pi) = if j > 0 { (row, (j - 1) * w4) } else { (self.rows[r - 1].wait(), ((1 << (g.sh - 2)) - 1) * w4) };
            for x4 in 0..w4 {
                let (i, c) = (j * w4 + x4, ctb(x4));
                let e = row.edges[i];
                if e & (E_TU_H | E_PU_H) == 0 {
                    continue;
                }
                let tiles = j == 0 && g.tile[(r - 1) * g.cw + c] != g.tile[r * g.cw + c];
                let Some(d) = self.edge((prow, pi + x4, c), (row, i, c), e & E_TU_H != 0, tiles) else { continue };
                let x = x4 * 4;
                let (p, q) = if j > 0 {
                    let (p, q) = b.p[0].split_at_mut(j * 4 * w);
                    (&mut p[(j * 4 - 4) * w + x..], &mut q[x..])
                } else {
                    (&mut up[x..4 * w], &mut b.p[0][x..])
                };
                flat::<8, 4>(p, q, w, |l| luma(l, d.beta, d.tc, d.keep));
                if let Some(tc) = d.chroma.filter(|_| j % 4 == 0) {
                    for k in 0..2 {
                        let x = x / 2;
                        let (p, q) = if j > 0 {
                            let (p, q) = b.p[1 + k].split_at_mut(j * 2 * cw);
                            (&mut p[(j * 2 - 2) * cw + x..], &mut q[x..])
                        } else {
                            (&mut up[4 * w + k * w + x..][..w - x], &mut b.p[1 + k][x..])
                        };
                        flat::<4, 2>(p, q, cw, |l| chroma(l, tc[k], d.keep));
                    }
                }
            }
        }
        if r > 0 {
            self.edges.put(r - 1, 0, up);
            for c in 0..3 {
                self.tops.put(r, line_at(w, c), &b.p[c][..w >> (c > 0) as u32]);
            }
        }
    }

    /// Dopo che tutte le righe sono filtrate: riprende le linee finite dalla riga sotto e applica il SAO.
    pub fn finish(&self, b: &mut Band) {
        let (w, h) = (self.g.w, b.p[0].len() / self.g.w);
        if b.r + 1 < self.g.ch {
            self.edges.get(b.r, w, &mut b.p[0][(h - 3) * w..]);
            for k in 0..2 {
                self.edges.get(b.r, 4 * w + k * w + w / 2, &mut b.p[1 + k][(h / 2 - 1) * w / 2..]);
            }
        }
        if self.g.sps.sao {
            (0..3).for_each(|c| self.sao(b, c));
        }
    }

    /// I pixel del CTB `rn` si possono usare per il SAO del CTB `rs`.
    fn sao_reach(&self, (cx, cy): (usize, usize), dx: i32, dy: i32) -> bool {
        let g = self.g;
        let (nx, ny) = (cx as i32 + dx, cy as i32 + dy);
        if nx < 0 || ny < 0 || nx as usize >= g.cw || ny as usize >= g.ch {
            return false;
        }
        let (nx, ny) = (nx as usize, ny as usize);
        let (sc, sn) = (self.rows[cy].wait().slice[cx], self.rows[ny].wait().slice[nx]);
        if sn < 0 {
            return false;
        }
        let (rs, rn) = (cy * g.cw + cx, ny * g.cw + nx);
        // Fra due fette decide quella che viene dopo.
        let later = if g.rs2ts[rn] < g.rs2ts[rs] { sc } else { sn };
        (sc == sn || self.slices[later as usize].hdr.lf_across_slices) && (g.tile[rs] == g.tile[rn] || g.pps.lf_across_tiles)
    }

    fn sao(&self, b: &mut Band, c: usize) {
        let (g, r) = (self.g, b.r);
        let row = self.rows[r].wait();
        let s = (c > 0) as u32;
        let (w, n) = (g.w >> s, 1usize << g.sh >> s);
        let h = b.p[c].len() / w;
        struct Job {
            x: [usize; 2],
            typ: u8,
            band: i16,
            /// Direzione dei due vicini: (dx, dy).
            dir: (isize, usize),
            off: [i16; 4],
            /// Quali CTB attorno si possono leggere, [riga][colonna].
            reach: [[bool; 3]; 3],
        }
        let mut jobs: Vec<Job> = Vec::new();
        for cx in 0..g.cw {
            let (sl, sao) = (row.slice[cx], &row.sao[cx]);
            if sl < 0 || sao.typ[c] == 0 {
                continue;
            }
            let hdr = &self.slices[sl as usize].hdr;
            if !(if c == 0 { hdr.sao_luma } else { hdr.sao_chroma }) {
                continue;
            }
            jobs.push(Job {
                x: [cx * n, ((cx + 1) * n).min(w)],
                typ: sao.typ[c],
                band: sao.band[c] as i16,
                dir: [(1, 0), (0, 1), (1, 1), (-1, 1)][sao.eo[c] as usize & 3],
                off: sao.off[c].map(|v| v as i16),
                reach: core::array::from_fn(|j| core::array::from_fn(|i| (i, j) == (1, 1) || (sao.typ[c] == 2 && self.sao_reach((cx, r), i as i32 - 1, j as i32 - 1)))),
            });
        }
        if jobs.is_empty() {
            return;
        }
        let exempt = g.pps.transquant_bypass || (g.sps.pcm && g.sps.pcm_loop_filter_disabled);
        let [prev, cur, next] = &mut b.s.sao;
        [&mut *prev, &mut *cur, &mut *next].into_iter().for_each(|v| v.resize(w, 0));
        if r > 0 {
            let at = if c == 0 { 3 * w } else { (4 + c - 1) * g.w + w };
            self.edges.get(r - 1, at, prev);
        }
        cur.copy_from_slice(&b.p[c][..w]);
        for y in 0..h {
            if y + 1 < h {
                next.copy_from_slice(&b.p[c][(y + 1) * w..][..w]);
            } else if r + 1 < g.ch {
                self.tops.get(r + 1, line_at(g.w, c), next);
            }
            let line = &mut b.p[c][y * w..][..w];
            for j in &jobs {
                let [x0, x1] = j.x;
                if j.typ == 1 {
                    band(&mut line[x0..x1], j.band, &j.off);
                } else {
                    let (dx, dy) = j.dir;
                    let (a, z): (&[u8], &[u8]) = if dy == 1 { (prev, next) } else { (cur, cur) };
                    // In quale riga di CTB cadono i due vicini.
                    let (ja, jz) = (if y < dy { 0 } else { 1 }, if y + dy >= h { 2 } else { 1 });
                    let col = |x: isize| if x < x0 as isize { 0 } else if x >= x1 as isize { 2 } else { 1 };
                    let ok = |x: usize| j.reach[ja][col(x as isize - dx)] && j.reach[jz][col(x as isize + dx)];
                    // Solo i pixel agli estremi possono avere vicini in altre colonne di CTB.
                    let lo = x0 + !ok(x0) as usize;
                    let hi = x1 - !ok(x1 - 1) as usize;
                    let mut run = |x: usize, e: usize| {
                        let at = |d: isize| (x as isize + d) as usize;
                        eo(&mut line[x..e], &cur[x..], &a[at(-dx)..], &z[at(dx)..], &j.off);
                    };
                    if x1 - x0 >= 3 && ok(x0 + 1) {
                        run(lo, hi);
                    } else {
                        [x0, x1 - 1].into_iter().filter(|&x| ok(x)).for_each(|x| run(x, x + 1));
                    }
                }
                if exempt {
                    for x in (x0..x1).step_by(4 >> s) {
                        if row.flags[g.i4(x << s, y << s)] & F_NOFILT != 0 {
                            let e = (x + (4 >> s)).min(x1);
                            line[x..e].copy_from_slice(&cur[x..e]);
                        }
                    }
                }
            }
            core::mem::swap(prev, cur);
            core::mem::swap(cur, next);
        }
    }
}

/// SAO a bande: si corregge chi sta in quattro bande consecutive da `first`.
fn band(o: &mut [u8], first: i16, off: &[i16; 4]) {
    for o in o {
        let k = ((*o >> 3) as i16 - first) & 31;
        let d = if k < 4 { off[k as usize & 3] } else { 0 };
        *o = (*o as i16 + d).clamp(0, 255) as u8;
    }
}

/// SAO ai bordi: ogni pixel `v` si confronta con i vicini `a` e `z`.
fn eo(o: &mut [u8], v: &[u8], a: &[u8], z: &[u8], off: &[i16; 4]) {
    let n = o.len();
    let (v, a, z) = (&v[..n], &a[..n], &z[..n]);
    for i in 0..n {
        let c = v[i] as i16;
        let sign = |b: u8| (v[i] > b) as i16 - (v[i] < b) as i16;
        let e = sign(a[i]) + sign(z[i]);
        let on = |k: i16, d: i16| -((e == k) as i16) & d;
        o[i] = (c + (on(-2, off[0]) | on(-1, off[1]) | on(1, off[2]) | on(2, off[3]))).clamp(0, 255) as u8;
    }
}
