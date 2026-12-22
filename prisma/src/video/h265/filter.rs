//! Filtri in-loop di H.265: deblocking e SAO.
use super::frame::*;
use super::pic::MvField;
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

impl Frame {
    /// Intensità del filtro sul bordo sinistro (verticale) o alto del blocco 4×4 in (x, y); 0 = nessun filtro.
    fn edge_bs(&self, x: usize, y: usize, vertical: bool) -> u8 {
        let i = self.i4(x, y);
        let e = self.edges[i];
        let (tu, pu) = if vertical { (E_TU_V, E_PU_V) } else { (E_TU_H, E_PU_H) };
        if e & (tu | pu) == 0 {
            return 0;
        }
        let (px, py) = if vertical { (x - 1, y) } else { (x, y - 1) };
        let ip = self.i4(px, py);
        let sh = self.sps.ctb_log2;
        let (rq, rp) = ((y >> sh) * self.cw + (x >> sh), (py >> sh) * self.cw + (px >> sh));
        let (sq, sp) = (self.ctb_slice[rq], self.ctb_slice[rp]);
        if sq < 0 || sp < 0 {
            return 0;
        }
        let s = &self.slices[sq as usize];
        if s.deblock_disabled {
            return 0;
        }
        if self.slices[sp as usize].addr != s.addr && !s.lf_across {
            return 0;
        }
        if self.tile_id[rq] != self.tile_id[rp] && !self.pps.lf_across_tiles {
            return 0;
        }
        let (fp, fq) = (self.flags[ip], self.flags[i]);
        if (fp | fq) & F_INTRA != 0 {
            return 2;
        }
        if e & tu != 0 && (fp | fq) & F_NZ != 0 {
            return 1;
        }
        motion_bs(&self.pic.mvf[ip], &self.pic.mvf[i])
    }

    pub fn deblock(&mut self) {
        for vertical in [true, false] {
            let (w4, h4) = (self.w4, self.h4);
            for by in 0..h4 {
                for bx in 0..w4 {
                    let (x, y) = (bx * 4, by * 4);
                    if vertical && (x == 0 || x % 8 != 0) {
                        continue;
                    }
                    if !vertical && (y == 0 || y % 8 != 0) {
                        continue;
                    }
                    let bs = self.edge_bs(x, y, vertical);
                    if bs == 0 {
                        continue;
                    }
                    self.filter_luma(x, y, vertical, bs);
                    if bs == 2 {
                        let on_grid = if vertical { x % 16 == 0 } else { y % 16 == 0 };
                        if on_grid {
                            for c in 1..3 {
                                self.filter_chroma(c, x, y, vertical);
                            }
                        }
                    }
                }
            }
        }
    }

    fn filter_luma(&mut self, x: usize, y: usize, vertical: bool, bs: u8) {
        let i = self.i4(x, y);
        let ip = if vertical { self.i4(x - 1, y) } else { self.i4(x, y - 1) };
        let (qpq, qpp) = (self.qp[i] as i32, self.qp[ip] as i32);
        let qpl = (qpq + qpp + 1) >> 1;
        let sh = self.sps.ctb_log2;
        let s = &self.slices[self.ctb_slice[(y >> sh) * self.cw + (x >> sh)] as usize];
        let beta = BETA[(qpl + s.beta_off).clamp(0, 51) as usize] as i32;
        let tc = TC[(qpl + 2 * (bs as i32 - 1) + s.tc_off).clamp(0, 53) as usize] as i32;
        let no_p = self.flags[ip] & F_NOFILT != 0;
        let no_q = self.flags[i] & F_NOFILT != 0;
        let stride = self.pic.w;
        let (across, along) = if vertical { (1isize, stride as isize) } else { (stride as isize, 1isize) };
        let base = (y * stride + x) as isize;
        let pl = &mut self.pic.y;
        let g = |pl: &Vec<u8>, line: isize, k: isize| -> i32 { pl[(base + line * along + k * across) as usize] as i32 };
        // p_k = g(-k-1), q_k = g(k)
        let dp0 = (g(pl, 0, -3) - 2 * g(pl, 0, -2) + g(pl, 0, -1)).abs();
        let dp3 = (g(pl, 3, -3) - 2 * g(pl, 3, -2) + g(pl, 3, -1)).abs();
        let dq0 = (g(pl, 0, 2) - 2 * g(pl, 0, 1) + g(pl, 0, 0)).abs();
        let dq3 = (g(pl, 3, 2) - 2 * g(pl, 3, 1) + g(pl, 3, 0)).abs();
        let (dpq0, dpq3) = (dp0 + dq0, dp3 + dq3);
        let (dp, dq) = (dp0 + dp3, dq0 + dq3);
        let d = dpq0 + dpq3;
        if d >= beta {
            return;
        }
        let strong = |pl: &Vec<u8>, line: isize, dpq: i32| -> bool {
            2 * dpq < (beta >> 2) && (g(pl, line, -4) - g(pl, line, -1)).abs() + (g(pl, line, 0) - g(pl, line, 3)).abs() < (beta >> 3) && (g(pl, line, -1) - g(pl, line, 0)).abs() < ((5 * tc + 1) >> 1)
        };
        let de2 = strong(pl, 0, dpq0) && strong(pl, 3, dpq3);
        let dep = dp < ((beta + (beta >> 1)) >> 3);
        let deq = dq < ((beta + (beta >> 1)) >> 3);
        for line in 0..4isize {
            let o = |k: isize| (base + line * along + k * across) as usize;
            let (p3, p2, p1, p0) = (pl[o(-4)] as i32, pl[o(-3)] as i32, pl[o(-2)] as i32, pl[o(-1)] as i32);
            let (q0, q1, q2, q3) = (pl[o(0)] as i32, pl[o(1)] as i32, pl[o(2)] as i32, pl[o(3)] as i32);
            if de2 {
                if !no_p {
                    pl[o(-1)] = ((p2 + 2 * p1 + 2 * p0 + 2 * q0 + q1 + 4) >> 3).clamp(p0 - 2 * tc, p0 + 2 * tc).clamp(0, 255) as u8;
                    pl[o(-2)] = ((p2 + p1 + p0 + q0 + 2) >> 2).clamp(p1 - 2 * tc, p1 + 2 * tc).clamp(0, 255) as u8;
                    pl[o(-3)] = ((2 * p3 + 3 * p2 + p1 + p0 + q0 + 4) >> 3).clamp(p2 - 2 * tc, p2 + 2 * tc).clamp(0, 255) as u8;
                }
                if !no_q {
                    pl[o(0)] = ((p1 + 2 * p0 + 2 * q0 + 2 * q1 + q2 + 4) >> 3).clamp(q0 - 2 * tc, q0 + 2 * tc).clamp(0, 255) as u8;
                    pl[o(1)] = ((p0 + q0 + q1 + q2 + 2) >> 2).clamp(q1 - 2 * tc, q1 + 2 * tc).clamp(0, 255) as u8;
                    pl[o(2)] = ((p0 + q0 + q1 + 3 * q2 + 2 * q3 + 4) >> 3).clamp(q2 - 2 * tc, q2 + 2 * tc).clamp(0, 255) as u8;
                }
            } else {
                let mut delta = (9 * (q0 - p0) - 3 * (q1 - p1) + 8) >> 4;
                if delta.abs() < tc * 10 {
                    delta = delta.clamp(-tc, tc);
                    if !no_p {
                        pl[o(-1)] = (p0 + delta).clamp(0, 255) as u8;
                    }
                    if !no_q {
                        pl[o(0)] = (q0 - delta).clamp(0, 255) as u8;
                    }
                    if dep && !no_p {
                        let dlt = ((((p2 + p0 + 1) >> 1) - p1 + delta) >> 1).clamp(-(tc >> 1), tc >> 1);
                        pl[o(-2)] = (p1 + dlt).clamp(0, 255) as u8;
                    }
                    if deq && !no_q {
                        let dlt = ((((q2 + q0 + 1) >> 1) - q1 - delta) >> 1).clamp(-(tc >> 1), tc >> 1);
                        pl[o(1)] = (q1 + dlt).clamp(0, 255) as u8;
                    }
                }
            }
        }
    }

    fn filter_chroma(&mut self, c: usize, x: usize, y: usize, vertical: bool) {
        let i = self.i4(x, y);
        let ip = if vertical { self.i4(x - 1, y) } else { self.i4(x, y - 1) };
        let (qpq, qpp) = (self.qp[i] as i32, self.qp[ip] as i32);
        let off = if c == 1 { self.pps.cb_off } else { self.pps.cr_off };
        let qpi = ((qpq + qpp + 1) >> 1) + off;
        let qpc = if qpi < 30 {
            qpi
        } else if qpi >= 44 {
            qpi - 6
        } else {
            [29, 30, 31, 32, 33, 33, 34, 34, 35, 35, 36, 36, 37, 37][(qpi - 30) as usize]
        };
        let sh = self.sps.ctb_log2;
        let s = &self.slices[self.ctb_slice[(y >> sh) * self.cw + (x >> sh)] as usize];
        let tc = TC[(qpc + 2 + s.tc_off).clamp(0, 53) as usize] as i32;
        let no_p = self.flags[ip] & F_NOFILT != 0;
        let no_q = self.flags[i] & F_NOFILT != 0;
        let stride = self.pic.w / 2;
        let (across, along) = if vertical { (1isize, stride as isize) } else { (stride as isize, 1isize) };
        let base = ((y / 2) * stride + x / 2) as isize;
        let pl = if c == 1 { &mut self.pic.u } else { &mut self.pic.v };
        for line in 0..2isize {
            let o = |k: isize| (base + line * along + k * across) as usize;
            let (p1, p0, q0, q1) = (pl[o(-2)] as i32, pl[o(-1)] as i32, pl[o(0)] as i32, pl[o(1)] as i32);
            let delta = ((((q0 - p0) << 2) + p1 - q1 + 4) >> 3).clamp(-tc, tc);
            if !no_p {
                pl[o(-1)] = (p0 + delta).clamp(0, 255) as u8;
            }
            if !no_q {
                pl[o(0)] = (q0 - delta).clamp(0, 255) as u8;
            }
        }
    }

    pub fn apply_sao(&mut self) {
        if !self.sps.sao {
            return;
        }
        let cw = self.cw;
        let sh = self.sps.ctb_log2;
        let check_flags = self.pps.transquant_bypass || (self.sps.pcm && self.sps.pcm_loop_filter_disabled);
        for c in 0..3usize {
            let sub = (c > 0) as usize;
            let (pw, ph) = (self.pic.w >> sub, self.pic.h >> sub);
            // nessun CTB usa il SAO su questa componente: niente da fare
            let any = (0..cw * self.ch).any(|rs| {
                let si = self.ctb_slice[rs];
                si >= 0 && self.sao[rs].typ[c] != 0 && if c == 0 { self.slices[si as usize].sao_luma } else { self.slices[si as usize].sao_chroma }
            });
            if !any {
                continue;
            }
            let src: Vec<u8> = match c {
                0 => self.pic.y.clone(),
                1 => self.pic.u.clone(),
                _ => self.pic.v.clone(),
            };
            let mut out = src.clone();
            let csz = (1usize << sh) >> sub;
            for rs in 0..cw * self.ch {
                let si = self.ctb_slice[rs];
                if si < 0 {
                    continue;
                }
                let sl = &self.slices[si as usize];
                if (c == 0 && !sl.sao_luma) || (c > 0 && !sl.sao_chroma) {
                    continue;
                }
                let sao = self.sao[rs];
                let typ = sao.typ[c];
                if typ == 0 {
                    continue;
                }
                let (cx, cy) = ((rs % cw) * csz, (rs / cw) * csz);
                let (ex, ey) = ((cx + csz).min(pw), (cy + csz).min(ph));
                let off = sao.off[c];
                let (dx, dy): (i32, i32) = match sao.eo[c] {
                    0 => (1, 0),
                    1 => (0, 1),
                    2 => (1, 1),
                    _ => (-1, 1),
                };
                let toff = dy as isize * pw as isize + dx as isize;
                for y in cy..ey {
                    let border_row = y == cy || y + 1 == ey;
                    for x in cx..ex {
                        if check_flags && self.flags[self.i4(x << sub, y << sub)] & F_NOFILT != 0 {
                            continue;
                        }
                        let v = src[y * pw + x] as i32;
                        let add = if typ == 1 {
                            let k = ((v >> 3) - sao.band[c] as i32) & 31;
                            if k < 4 { off[k as usize] as i32 } else { 0 }
                        } else {
                            let border = border_row || x == cx || x + 1 == ex;
                            let (ax, ay) = (x as i32 - dx, y as i32 - dy);
                            let (bx, by) = (x as i32 + dx, y as i32 + dy);
                            if border && (ax < 0 || ay < 0 || bx < 0 || by < 0 || ax as usize >= pw || bx as usize >= pw || ay as usize >= ph || by as usize >= ph) {
                                0
                            } else if border && (!self.sao_neighbor_ok(rs, x << sub, y << sub, (ax as usize) << sub, (ay as usize) << sub) || !self.sao_neighbor_ok(rs, x << sub, y << sub, (bx as usize) << sub, (by as usize) << sub)) {
                                0
                            } else {
                                let i = (y * pw + x) as isize;
                                let a = src[(i - toff) as usize] as i32;
                                let b = src[(i + toff) as usize] as i32;
                                let e = 2 + (v - a).signum() + (v - b).signum();
                                match e {
                                    0 => off[0] as i32,
                                    1 => off[1] as i32,
                                    3 => off[2] as i32,
                                    4 => off[3] as i32,
                                    _ => 0,
                                }
                            }
                        };
                        if add != 0 {
                            out[y * pw + x] = (v + add).clamp(0, 255) as u8;
                        }
                    }
                }
            }
            match c {
                0 => self.pic.y = out,
                1 => self.pic.u = out,
                _ => self.pic.v = out,
            }
        }
    }

    /// Il campione vicino (in coordinate luma) può essere usato dal SAO del campione corrente.
    fn sao_neighbor_ok(&self, rs: usize, lx: usize, ly: usize, nx: usize, ny: usize) -> bool {
        let sh = self.sps.ctb_log2;
        let rn = (ny >> sh) * self.cw + (nx >> sh);
        if rn == rs {
            return true;
        }
        let (sc, sn) = (self.ctb_slice[rs], self.ctb_slice[rn]);
        if sn < 0 {
            return false;
        }
        let (cur, nb) = (&self.slices[sc as usize], &self.slices[sn as usize]);
        if cur.addr != nb.addr {
            let (zc, zn) = (self.zs[self.i4(lx, ly)], self.zs[self.i4(nx, ny)]);
            if zn < zc && !cur.lf_across {
                return false;
            }
            if zc < zn && !nb.lf_across {
                return false;
            }
        }
        if self.tile_id[rs] != self.tile_id[rn] && !self.pps.lf_across_tiles {
            return false;
        }
        true
    }
}
