//! Filtro anti-blocchi di H.264 (8.7), immagini a fotogramma intero.
use super::mb::{MbInfo, SliceInfo};
use super::recon::{Band, View};
use super::tab::{ALPHA, BETA, CHROMA_QP, TC0};

fn mvdiff(a: [i16; 2], b: [i16; 2]) -> bool {
    (a[0] as i32 - b[0] as i32).abs() >= 4 || (a[1] as i32 - b[1] as i32).abs() >= 4
}

/// Le linee di pixel attorno a un bordo, dal lato p (`N` = 16 per il luma, 8 per il croma): il bordo sta a metà.
type Lines<const L: usize, const N: usize> = [[i16; N]; L];

/// Soglie di un bordo.
struct Edge {
    alpha: i16,
    beta: i16,
    /// Per ogni quarto del bordo; -1 = non si filtra.
    tc0: [i16; 4],
    strong: bool,
}

impl Edge {
    fn new(bs: [u8; 4], qp: i32, si: &SliceInfo) -> Option<Edge> {
        if bs == [0; 4] {
            return None;
        }
        let ia = (qp + si.hdr.alpha_off).clamp(0, 51) as usize;
        let ib = (qp + si.hdr.beta_off).clamp(0, 51) as usize;
        let (alpha, beta) = (ALPHA[ia] as i16, BETA[ib] as i16);
        // La forza 4 c'è solo ai bordi del macroblocco, e vale per tutto il bordo.
        let tc0 = bs.map(|b| if b == 0 { -1 } else { TC0[ia][(b as usize - 1).min(2)] as i16 });
        (alpha != 0 && beta != 0).then_some(Edge { alpha, beta, tc0, strong: bs[0] == 4 })
    }

    /// Per ogni pixel del bordo tutti i bit a 1 se si filtra; `None` se non tocca a nessuno.
    #[inline(always)]
    fn mask<const N: usize>(&self, p1: &[i16; N], p0: &[i16; N], q0: &[i16; N], q1: &[i16; N], tc0: &[i16; N]) -> Option<[i16; N]> {
        let m: [i16; N] = core::array::from_fn(|i| {
            -(((p0[i] - q0[i]).abs() < self.alpha) as i16 & ((p1[i] - p0[i]).abs() < self.beta) as i16 & ((q1[i] - q0[i]).abs() < self.beta) as i16 & (tc0[i] >= 0) as i16)
        });
        (m.iter().fold(0, |a, x| a | x) != 0).then_some(m)
    }

    /// Filtra otto linee di luma (p3…p0, q0…q3); falso se non cambia niente.
    fn luma(&self, l: &mut Lines<8, 16>) -> bool {
        let tc0: [i16; 16] = core::array::from_fn(|i| self.tc0[i / 4]);
        let [p3, p2, p1, p0, q0, q1, q2, q3] = *l;
        let Some(m) = self.mask(&p1, &p0, &q0, &q1, &tc0) else { return false };
        let ap: [i16; 16] = core::array::from_fn(|i| -(((p2[i] - p0[i]).abs() < self.beta) as i16));
        let aq: [i16; 16] = core::array::from_fn(|i| -(((q2[i] - q0[i]).abs() < self.beta) as i16));
        if self.strong {
            let small = (self.alpha >> 2) + 2;
            let sm: [i16; 16] = core::array::from_fn(|i| -(((p0[i] - q0[i]).abs() < small) as i16));
            // Un lato: dal bordo verso l'interno a0…a3, dall'altra parte b0 e b1.
            let side = |a: [&[i16; 16]; 4], b: [&[i16; 16]; 2], near: &[i16; 16]| -> [[i16; 16]; 3] {
                let [a0, a1, a2, a3] = a;
                let [b0, b1] = b;
                let k: [i16; 16] = core::array::from_fn(|i| near[i] & sm[i]);
                [
                    core::array::from_fn(|i| {
                        let v = (((a2[i] + 2 * a1[i] + 2 * a0[i] + 2 * b0[i] + b1[i] + 4) >> 3) & k[i]) | (((2 * a1[i] + a0[i] + b1[i] + 2) >> 2) & !k[i]);
                        (v & m[i]) | (a0[i] & !m[i])
                    }),
                    core::array::from_fn(|i| {
                        let k = k[i] & m[i];
                        (((a2[i] + a1[i] + a0[i] + b0[i] + 2) >> 2) & k) | (a1[i] & !k)
                    }),
                    core::array::from_fn(|i| {
                        let k = k[i] & m[i];
                        (((2 * a3[i] + 3 * a2[i] + a1[i] + a0[i] + b0[i] + 4) >> 3) & k) | (a2[i] & !k)
                    }),
                ]
            };
            [l[3], l[2], l[1]] = side([&p0, &p1, &p2, &p3], [&q0, &q1], &ap);
            [l[4], l[5], l[6]] = side([&q0, &q1, &q2, &q3], [&p0, &p1], &aq);
        } else {
            for i in 0..16 {
                let t = tc0[i];
                let tc = t - ap[i] - aq[i];
                let d = ((((q0[i] - p0[i]) << 2) + (p1[i] - q1[i]) + 4) >> 3).min(tc).max(-tc) & m[i];
                l[3][i] = (p0[i] + d).clamp(0, 255);
                l[4][i] = (q0[i] - d).clamp(0, 255);
                let mid = (p0[i] + q0[i] + 1) >> 1;
                l[2][i] = p1[i] + (((p2[i] + mid - (p1[i] << 1)) >> 1).min(t).max(-t) & ap[i] & m[i]);
                l[5][i] = q1[i] + (((q2[i] + mid - (q1[i] << 1)) >> 1).min(t).max(-t) & aq[i] & m[i]);
            }
        }
        true
    }

    /// Filtra quattro linee di croma (p1, p0, q0, q1).
    fn chroma(&self, l: &mut Lines<4, 8>) -> bool {
        let tc0: [i16; 8] = core::array::from_fn(|i| self.tc0[i / 2]);
        let [p1, p0, q0, q1] = *l;
        let Some(m) = self.mask(&p1, &p0, &q0, &q1, &tc0) else { return false };
        for i in 0..8 {
            if self.strong {
                l[1][i] = (((2 * p1[i] + p0[i] + q1[i] + 2) >> 2) & m[i]) | (p0[i] & !m[i]);
                l[2][i] = (((2 * q1[i] + q0[i] + p1[i] + 2) >> 2) & m[i]) | (q0[i] & !m[i]);
            } else {
                let tc = tc0[i] + 1;
                let d = ((((q0[i] - p0[i]) << 2) + (p1[i] - q1[i]) + 4) >> 3).min(tc).max(-tc) & m[i];
                l[1][i] = (p0[i] + d).clamp(0, 255);
                l[2][i] = (q0[i] - d).clamp(0, 255);
            }
        }
        true
    }
}

/// Bordo verticale: `b` comincia `L / 2` pixel prima del bordo.
fn upright<const L: usize, const N: usize>(b: &mut [u8], st: usize, f: impl Fn(&mut Lines<L, N>) -> bool) {
    let mut l = [[0i16; N]; L];
    for (i, r) in b.chunks(st).take(N).enumerate() {
        for (l, &v) in l.iter_mut().zip(&r[..L]) {
            l[i] = v as i16;
        }
    }
    if f(&mut l) {
        for (i, r) in b.chunks_mut(st).take(N).enumerate() {
            for (l, v) in l.iter().zip(&mut r[..L]) {
                *v = l[i] as u8;
            }
        }
    }
}

/// Bordo orizzontale: le linee sopra stanno in `up` se il bordo è quello della riga di macroblocchi, se no in `b`,
/// che comincia dalla prima linea da leggere.
fn flat<const L: usize, const N: usize>(up: Option<&mut [[u8; N]]>, b: &mut [u8], st: usize, f: impl Fn(&mut Lines<L, N>) -> bool) {
    let n = up.as_ref().map_or(0, |u| u.len());
    let mut l = [[0i16; N]; L];
    let wide = |s: &[u8], l: &mut [i16; N]| l.iter_mut().zip(&s[..N]).for_each(|(l, &v)| *l = v as i16);
    let thin = |l: &[i16; N], s: &mut [u8]| s[..N].iter_mut().zip(l).for_each(|(s, &v)| *s = v as u8);
    up.iter().flat_map(|u| u.iter()).zip(&mut l).for_each(|(s, l)| wide(s, l));
    b.chunks(st).zip(&mut l[n..]).for_each(|(s, l)| wide(s, l));
    if f(&mut l) {
        l[n..].iter().zip(b.chunks_mut(st)).for_each(|(l, s)| thin(l, s));
        if let Some(u) = up {
            l.iter().zip(u).for_each(|(l, s)| thin(l, s));
        }
    }
}

impl View<'_> {
    /// Filtra una riga, dopo averla ricostruita.
    ///
    /// L'ordine è quello della norma: il bordo in alto di un macroblocco viene dopo tutti i filtri di chi gli sta sopra
    /// e del vicino a destra di quello. Le ultime linee di una riga passano quindi a quella sotto in `edges` (quattro di
    /// luma, due per croma), che le finisce; alla fine `settle` le riporta al loro posto.
    pub fn deblock(&self, b: &mut Band) {
        let _g = self.edges.guard(b.r);
        let w = self.mbw * 16;
        for x in 0..self.mbw {
            self.filter_mb(x, b);
            if b.r + 1 < self.mbh {
                // Il prossimo macroblocco cambia ancora gli ultimi tre pixel di questo: allora si riscrivono.
                let (x0, x1) = ((x * 16).saturating_sub(4), x * 16 + 16);
                for j in 0..4 {
                    self.edges.put(b.r, j * w + x0, &b.y[(12 + j) * w + x0..(12 + j) * w + x1]);
                }
                for k in 0..2 {
                    for j in 0..2 {
                        self.edges.put(b.r, w * 4 + k * w + j * w / 2 + x0 / 2, &b.c[k][(6 + j) * w / 2 + x0 / 2..(6 + j) * w / 2 + x1 / 2]);
                    }
                }
                self.edges.step(b.r, x + 1);
            }
        }
    }

    /// Le linee finite dalla riga sotto tornano in fondo a questa.
    pub fn settle(&self, b: &mut Band) {
        let w = self.mbw * 16;
        if b.r + 1 < self.mbh {
            self.edges.get(b.r, w, &mut b.y[13 * w..]);
            for k in 0..2 {
                self.edges.get(b.r, w * 4 + k * w + w / 2, &mut b.c[k][7 * w / 2..]);
            }
        }
    }

    /// Un macroblocco di una riga già arrivata.
    fn at(&self, a: usize) -> &MbInfo {
        &self.rows[a / self.mbw].wait().mb[a % self.mbw]
    }

    /// Forza del filtro tra i blocchi 4×4 (gx, gy) e (hx, hy) in coordinate assolute, entrambi inter e senza coefficienti.
    fn motion(&self, p: (usize, usize), q: (usize, usize)) -> u8 {
        let (w4, w8) = (self.mbw * 4, self.mbw * 2);
        let get = |(x, y): (usize, usize)| {
            let m = &self.rows[y >> 2].wait().mo;
            let (i4, i8) = ((y & 3) * w4 + x, (y & 3) / 2 * w8 + x / 2);
            ([m.refid[0][i8], m.refid[1][i8]], [m.mv[0][i4], m.mv[1][i4]])
        };
        let ((pr, pm), (qr, qm)) = (get(p), get(q));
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

    /// Forza dei quattro pezzi del bordo `e` (in 4×4) del macroblocco, in verticale (`dir` 0) o in orizzontale.
    fn strength(&self, a: usize, pa: usize, dir: usize, e: usize) -> [u8; 4] {
        let (m, n) = (self.at(a), self.at(pa));
        if m.intra() || n.intra() {
            return [if e == 0 { 4 } else { 3 }; 4];
        }
        let (ox, oy) = (a % self.mbw * 4, a / self.mbw * 4);
        core::array::from_fn(|i| {
            let (x, y) = if dir == 0 { (e, i) } else { (i, e) };
            let (px, py) = if dir == 0 { ((e + 3) & 3, i) } else { (i, (e + 3) & 3) };
            if (n.cf >> (py * 4 + px)) & 1 == 1 || (m.cf >> (y * 4 + x)) & 1 == 1 {
                return 2;
            }
            let q = (ox + x, oy + y);
            self.motion(if dir == 0 { (q.0 - 1, q.1) } else { (q.0, q.1 - 1) }, q)
        })
    }

    fn filter_mb(&self, x: usize, b: &mut Band) {
        let (mbw, w) = (self.mbw, self.mbw * 16);
        let a = b.r * mbw + x;
        let m = self.at(a);
        if m.slice < 0 {
            return;
        }
        let si = &self.slices[m.slice as usize];
        if si.hdr.deblock_idc == 1 {
            return;
        }
        let ok = |n: usize| self.at(n).slice >= 0 && (si.hdr.deblock_idc != 2 || self.at(n).slice == m.slice);
        let near = [x > 0 && ok(a - 1), b.r > 0 && ok(a - mbw)];
        // Senza coefficienti e con un moto solo i bordi interni non si toccano.
        let whole = !m.intra() && m.one && m.cf == 0;
        let step = if m.t8 { 2 } else { 1 };
        for dir in 0..2 {
            for e in (0..if whole { 1 } else { 4 }).step_by(step) {
                if e == 0 && !near[dir] {
                    continue;
                }
                let pa = if e > 0 { a } else if dir == 0 { a - 1 } else { a - mbw };
                let bs = self.strength(a, pa, dir, e);
                if bs == [0; 4] {
                    continue;
                }
                let (pq, q) = (self.at(pa).qp as i32, m.qp as i32);
                let top = dir == 1 && e == 0;
                if top {
                    self.edges.wait(b.r - 1, (x + 2).min(mbw));
                }
                if let Some(f) = Edge::new(bs, (pq + q + 1) >> 1, si) {
                    let f = |l: &mut Lines<8, 16>| f.luma(l);
                    let px = x * 16;
                    if dir == 0 {
                        upright(&mut b.y[px + e * 4 - 4..], w, f);
                    } else if top {
                        let mut up = [[0u8; 16]; 4];
                        for (j, u) in up.iter_mut().enumerate() {
                            self.edges.get(b.r - 1, j * w + px, u);
                        }
                        flat(Some(&mut up), &mut b.y[px..], w, f);
                        for (j, u) in up.iter().enumerate().skip(1) {
                            self.edges.put(b.r - 1, j * w + px, u);
                        }
                    } else {
                        flat(None, &mut b.y[(e * 4 - 4) * w + px..], w, f);
                    }
                }
                // croma: bordi 0 e 2 del luma
                if e & 1 == 1 {
                    continue;
                }
                let (cw, px) = (w / 2, x * 8);
                for k in 0..2 {
                    let cq = |q: i32| CHROMA_QP[(q + si.pps.chroma_qp_offset[k]).clamp(0, 51) as usize] as i32;
                    let Some(f) = Edge::new(bs, (cq(pq) + cq(q) + 1) >> 1, si) else { continue };
                    let f = |l: &mut Lines<4, 8>| f.chroma(l);
                    if dir == 0 {
                        upright(&mut b.c[k][px + e * 2 - 2..], cw, f);
                    } else if top {
                        let at = w * 4 + k * w;
                        let mut up = [[0u8; 8]; 2];
                        for (j, u) in up.iter_mut().enumerate() {
                            self.edges.get(b.r - 1, at + j * cw + px, u);
                        }
                        flat(Some(&mut up), &mut b.c[k][px..], cw, f);
                        self.edges.put(b.r - 1, at + cw + px, &up[1]);
                    } else {
                        flat(None, &mut b.c[k][(e * 2 - 2) * cw + px..], cw, f);
                    }
                }
            }
        }
    }
}
