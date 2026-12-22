//! Filtro anti-blocchi di H.264 (8.7), immagini a fotogramma intero.
use super::mb::Cur;
use super::tab::{ALPHA, BETA, CHROMA_QP, TC0};

fn mvdiff(a: [i16; 2], b: [i16; 2]) -> bool {
    (a[0] as i32 - b[0] as i32).abs() >= 4 || (a[1] as i32 - b[1] as i32).abs() >= 4
}

/// Forza del filtro tra i blocchi 4×4 (gx, gy) e (hx, hy) in coordinate assolute, entrambi inter e senza coefficienti.
fn motion_bs(c: &Cur, p: (usize, usize), q: (usize, usize)) -> u8 {
    let (w4, w8) = (c.mbw * 4, c.mbw * 2);
    let pi8 = (p.1 / 2) * w8 + p.0 / 2;
    let qi8 = (q.1 / 2) * w8 + q.0 / 2;
    let (pi, qi) = (p.1 * w4 + p.0, q.1 * w4 + q.0);
    let pr = [c.pic.refid[0][pi8], c.pic.refid[1][pi8]];
    let qr = [c.pic.refid[0][qi8], c.pic.refid[1][qi8]];
    let pm = [c.pic.mv[0][pi], c.pic.mv[1][pi]];
    let qm = [c.pic.mv[0][qi], c.pic.mv[1][qi]];
    let pn = (pr[0] >= 0) as u8 + (pr[1] >= 0) as u8;
    let qn = (qr[0] >= 0) as u8 + (qr[1] >= 0) as u8;
    if pn != qn {
        return 1;
    }
    if pn == 1 {
        let (pa, pmv) = if pr[0] >= 0 { (pr[0], pm[0]) } else { (pr[1], pm[1]) };
        let (qa, qmv) = if qr[0] >= 0 { (qr[0], qm[0]) } else { (qr[1], qm[1]) };
        return (pa != qa || mvdiff(pmv, qmv)) as u8;
    }
    if pn == 0 {
        return 0;
    }
    if !((pr[0] == qr[0] && pr[1] == qr[1]) || (pr[0] == qr[1] && pr[1] == qr[0])) {
        return 1;
    }
    let d = if pr[0] != pr[1] {
        if pr[0] == qr[0] { mvdiff(pm[0], qm[0]) || mvdiff(pm[1], qm[1]) } else { mvdiff(pm[0], qm[1]) || mvdiff(pm[1], qm[0]) }
    } else {
        (mvdiff(pm[0], qm[0]) || mvdiff(pm[1], qm[1])) && (mvdiff(pm[0], qm[1]) || mvdiff(pm[1], qm[0]))
    };
    d as u8
}

#[allow(clippy::too_many_arguments)]
#[inline]
fn filter(buf: &mut [u8], o: usize, d: usize, bs: u8, alpha: i32, beta: i32, tc0: i32, luma: bool) {
    let p0 = buf[o - d] as i32;
    let p1 = buf[o - 2 * d] as i32;
    let q0 = buf[o] as i32;
    let q1 = buf[o + d] as i32;
    if (p0 - q0).abs() >= alpha || (p1 - p0).abs() >= beta || (q1 - q0).abs() >= beta {
        return;
    }
    if luma {
        let p2 = buf[o - 3 * d] as i32;
        let q2 = buf[o + 2 * d] as i32;
        let (ap, aq) = ((p2 - p0).abs(), (q2 - q0).abs());
        if bs < 4 {
            let tc = tc0 + (ap < beta) as i32 + (aq < beta) as i32;
            let delta = ((((q0 - p0) << 2) + (p1 - q1) + 4) >> 3).clamp(-tc, tc);
            buf[o - d] = (p0 + delta).clamp(0, 255) as u8;
            buf[o] = (q0 - delta).clamp(0, 255) as u8;
            if ap < beta {
                buf[o - 2 * d] = (p1 + ((p2 + ((p0 + q0 + 1) >> 1) - (p1 << 1)) >> 1).clamp(-tc0, tc0)) as u8;
            }
            if aq < beta {
                buf[o + d] = (q1 + ((q2 + ((p0 + q0 + 1) >> 1) - (q1 << 1)) >> 1).clamp(-tc0, tc0)) as u8;
            }
        } else {
            let small = (p0 - q0).abs() < ((alpha >> 2) + 2);
            if ap < beta && small {
                let p3 = buf[o - 4 * d] as i32;
                buf[o - d] = ((p2 + 2 * p1 + 2 * p0 + 2 * q0 + q1 + 4) >> 3) as u8;
                buf[o - 2 * d] = ((p2 + p1 + p0 + q0 + 2) >> 2) as u8;
                buf[o - 3 * d] = ((2 * p3 + 3 * p2 + p1 + p0 + q0 + 4) >> 3) as u8;
            } else {
                buf[o - d] = ((2 * p1 + p0 + q1 + 2) >> 2) as u8;
            }
            if aq < beta && small {
                let q3 = buf[o + 3 * d] as i32;
                buf[o] = ((p1 + 2 * p0 + 2 * q0 + 2 * q1 + q2 + 4) >> 3) as u8;
                buf[o + d] = ((p0 + q0 + q1 + q2 + 2) >> 2) as u8;
                buf[o + 2 * d] = ((2 * q3 + 3 * q2 + q1 + q0 + p0 + 4) >> 3) as u8;
            } else {
                buf[o] = ((2 * q1 + q0 + p1 + 2) >> 2) as u8;
            }
        }
    } else if bs < 4 {
        let tc = tc0 + 1;
        let delta = ((((q0 - p0) << 2) + (p1 - q1) + 4) >> 3).clamp(-tc, tc);
        buf[o - d] = (p0 + delta).clamp(0, 255) as u8;
        buf[o] = (q0 - delta).clamp(0, 255) as u8;
    } else {
        buf[o - d] = ((2 * p1 + p0 + q1 + 2) >> 2) as u8;
        buf[o] = ((2 * q1 + q0 + p1 + 2) >> 2) as u8;
    }
}

pub fn deblock(c: &mut Cur) {
    let (mbw, mbh) = (c.mbw, c.mbh);
    let w4 = mbw * 4;
    let pw = c.pic.w;
    for addr in 0..mbw * mbh {
        let m = c.mb[addr].clone();
        if m.slice < 0 {
            continue;
        }
        let si = c.slices[m.slice as usize];
        if si.idc == 1 {
            continue;
        }
        let (mbx, mby) = (addr % mbw, addr / mbw);
        let ok = |n: usize| c.mb[n].slice >= 0 && (si.idc != 2 || c.mb[n].slice == m.slice);
        let left = mbx > 0 && ok(addr - 1);
        let top = mby > 0 && ok(addr - mbw);
        for dir in 0..2 {
            // dir 0: bordi verticali (filtra in orizzontale); dir 1: bordi orizzontali
            let mut bsv = [[0u8; 4]; 4];
            for e in 0..4 {
                if e == 0 && !(if dir == 0 { left } else { top }) {
                    continue;
                }
                if m.t8 && e & 1 == 1 {
                    continue;
                }
                let pm = if e == 0 { if dir == 0 { &c.mb[addr - 1] } else { &c.mb[addr - mbw] } } else { &m };
                for i in 0..4 {
                    let (q, p) = if dir == 0 {
                        ((e, i), if e == 0 { (3, i) } else { (e - 1, i) })
                    } else {
                        ((i, e), if e == 0 { (i, 3) } else { (i, e - 1) })
                    };
                    let pbit = p.1 * 4 + p.0;
                    let qbit = q.1 * 4 + q.0;
                    bsv[e][i] = if m.intra() || pm.intra() {
                        if e == 0 { 4 } else { 3 }
                    } else if (pm.cf >> pbit) & 1 == 1 || (m.cf >> qbit) & 1 == 1 {
                        2
                    } else {
                        let (ox, oy) = (mbx * 4, mby * 4);
                        let (pa, qa) = if e == 0 {
                            if dir == 0 { ((ox - 1, oy + i), (ox, oy + i)) } else { ((ox + i, oy - 1), (ox + i, oy)) }
                        } else {
                            ((ox + p.0, oy + p.1), (ox + q.0, oy + q.1))
                        };
                        motion_bs(c, pa, qa)
                    };
                }
            }
            let _ = w4;
            // luma
            for e in 0..4 {
                if e == 0 && !(if dir == 0 { left } else { top }) {
                    continue;
                }
                if m.t8 && e & 1 == 1 {
                    continue;
                }
                let pq = if e == 0 {
                    if dir == 0 { c.mb[addr - 1].qp as i32 } else { c.mb[addr - mbw].qp as i32 }
                } else {
                    m.qp as i32
                };
                let qpav = (pq + m.qp as i32 + 1) >> 1;
                let ia = (qpav + si.alpha).clamp(0, 51) as usize;
                let ib = (qpav + si.beta).clamp(0, 51) as usize;
                let (alpha, beta) = (ALPHA[ia] as i32, BETA[ib] as i32);
                if alpha == 0 || beta == 0 {
                    continue;
                }
                for i in 0..4 {
                    let bs = bsv[e][i];
                    if bs == 0 {
                        continue;
                    }
                    let tc0 = if bs < 4 { TC0[ia][bs as usize - 1] as i32 } else { 0 };
                    for k in 0..4 {
                        let (x, y) = if dir == 0 { (mbx * 16 + e * 4, mby * 16 + i * 4 + k) } else { (mbx * 16 + i * 4 + k, mby * 16 + e * 4) };
                        filter(&mut c.pic.y, y * pw + x, if dir == 0 { 1 } else { pw }, bs, alpha, beta, tc0, true);
                    }
                }
            }
            // croma: bordi 0 e 2 del luma
            for e in [0usize, 2] {
                if e == 0 && !(if dir == 0 { left } else { top }) {
                    continue;
                }
                let pidx = if e == 0 { if dir == 0 { addr - 1 } else { addr - mbw } } else { addr };
                for pl in 0..2 {
                    let cq = |q: i32| CHROMA_QP[(q + si.cqo[pl]).clamp(0, 51) as usize] as i32;
                    let qpav = (cq(c.mb[pidx].qp as i32) + cq(m.qp as i32) + 1) >> 1;
                    let ia = (qpav + si.alpha).clamp(0, 51) as usize;
                    let ib = (qpav + si.beta).clamp(0, 51) as usize;
                    let (alpha, beta) = (ALPHA[ia] as i32, BETA[ib] as i32);
                    if alpha == 0 || beta == 0 {
                        continue;
                    }
                    let cw = pw / 2;
                    for r in 0..8 {
                        let bs = bsv[e][r / 2];
                        if bs == 0 {
                            continue;
                        }
                        let tc0 = if bs < 4 { TC0[ia][bs as usize - 1] as i32 } else { 0 };
                        let (x, y) = if dir == 0 { (mbx * 8 + e * 2, mby * 8 + r) } else { (mbx * 8 + r, mby * 8 + e * 2) };
                        let buf = if pl == 0 { &mut c.pic.u } else { &mut c.pic.v };
                        filter(buf, y * cw + x, if dir == 0 { 1 } else { cw }, bs, alpha, beta, tc0, false);
                    }
                }
            }
        }
    }
}
