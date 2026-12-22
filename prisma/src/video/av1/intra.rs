//! Predizione dentro il fotogramma (sezione 7.11.2), tavolozza e croma dalla luma.
use super::tab::{DR_DERIV, FILTER_INTRA, SM};

/// Campioni d'angolo e bordi: l'indice 0 della specifica sta in `O`.
const O: usize = 16;
const N: usize = 304;

pub struct Edge {
    a: [u16; N],
    l: [u16; N],
}

/// Dove si predice: angolo in alto a sinistra e misure del blocco nel piano.
pub struct At {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
    pub left: bool,
    pub above: bool,
    pub right: bool,
    pub below: bool,
    /// Ultime coordinate utili del piano.
    pub max_x: usize,
    pub max_y: usize,
}

pub enum Mode {
    Dc,
    /// Angolo in gradi; vicino morbido (`None` senza filtro dei bordi).
    Dir(i32, Option<bool>),
    /// 0 entrambi, 1 verticale, 2 orizzontale.
    Smooth(u8),
    Paeth,
    Filter(usize),
}

impl Edge {
    pub fn new() -> Self {
        Edge { a: [0; N], l: [0; N] }
    }

    fn load(&mut self, p: &[u16], st: usize, at: &At, na: usize, nl: usize, bd: u32) {
        let (x, y) = (at.x, at.y);
        let half = 1u16 << (bd - 1);
        let a = &mut self.a[O..O + na];
        if at.above {
            let lim = at.max_x.min(x + if at.right { 2 * at.w } else { at.w } - 1);
            let row = &p[(y - 1) * st..][..lim + 1];
            let n = (lim + 1 - x).min(na);
            a[..n].copy_from_slice(&row[x..x + n]);
            a[n..].fill(row[x + n - 1]);
        } else {
            a.fill(if at.left { p[y * st + x - 1] } else { half - 1 });
        }
        let l = &mut self.l[O..O + nl];
        if at.left {
            let lim = at.max_y.min(y + if at.below { 2 * at.h } else { at.h } - 1);
            let n = (lim + 1 - y).min(nl);
            for (o, r) in l[..n].iter_mut().zip(p[y * st + x - 1..].iter().step_by(st)) {
                *o = *r;
            }
            let v = l[n - 1];
            l[n..].fill(v);
        } else {
            l.fill(if at.above { p[(y - 1) * st + x] } else { half + 1 });
        }
        let c = match (at.above, at.left) {
            (true, true) => p[(y - 1) * st + x - 1],
            (true, false) => p[(y - 1) * st + x],
            (false, true) => p[y * st + x - 1],
            _ => half,
        };
        self.a[O - 1] = c;
        self.l[O - 1] = c;
    }

    pub fn predict(&mut self, p: &mut [u16], st: usize, at: &At, mode: &Mode, bd: u32) {
        let (w, h) = (at.w, at.h);
        let (na, nl) = match mode {
            Mode::Dir(a, _) => (if *a < 90 { w + h } else { w }, if *a > 180 { w + h } else { h }),
            _ => (w, h),
        };
        self.load(p, st, at, na, nl, bd);
        let dst = &mut p[at.y * st + at.x..];
        let a = &self.a[O..O + w];
        let l = &self.l[O..O + h];
        match *mode {
            Mode::Dc => {
                let sum = |v: &[u16]| v.iter().map(|&x| x as u32).sum::<u32>();
                let (wu, hu) = (w as u32, h as u32);
                let v = match (at.left, at.above) {
                    (true, true) => (sum(a) + sum(l) + ((wu + hu) >> 1)) / (wu + hu),
                    (true, false) => (sum(l) + (hu >> 1)) / hu,
                    (false, true) => (sum(a) + (wu >> 1)) / wu,
                    _ => 1 << (bd - 1),
                } as u16;
                for r in dst.chunks_mut(st).take(h) {
                    r[..w].fill(v);
                }
            }
            Mode::Dir(ang, smooth) => self.dir(dst, st, at, ang, smooth, bd),
            Mode::Smooth(k) => {
                let (wx, wy) = (&SM[w..2 * w], &SM[h..2 * h]);
                let (br, bl) = (a[w - 1] as u32, l[h - 1] as u32);
                for (i, r) in dst.chunks_mut(st).take(h).enumerate() {
                    let r = &mut r[..w];
                    let (li, wi) = (l[i] as u32, wy[i] as u32);
                    let vb = (256 - wi) * bl;
                    match k {
                        0 => {
                            for j in 0..w {
                                let x = wx[j] as u32;
                                r[j] = ((wi * a[j] as u32 + vb + x * li + (256 - x) * br + 256) >> 9) as u16;
                            }
                        }
                        1 => {
                            for j in 0..w {
                                r[j] = ((wi * a[j] as u32 + vb + 128) >> 8) as u16;
                            }
                        }
                        _ => {
                            for j in 0..w {
                                let x = wx[j] as u32;
                                r[j] = ((x * li + (256 - x) * br + 128) >> 8) as u16;
                            }
                        }
                    }
                }
            }
            Mode::Paeth => {
                let c = self.a[O - 1] as i32;
                for (i, r) in dst.chunks_mut(st).take(h).enumerate() {
                    let li = l[i] as i32;
                    let r = &mut r[..w];
                    for j in 0..w {
                        let t = a[j] as i32;
                        let (pl, pt, pc) = ((t - c).abs(), (li - c).abs(), (t + li - 2 * c).abs());
                        let up = if pt <= pc { t } else { c };
                        r[j] = if pl <= pt && pl <= pc { li } else { up } as u16;
                    }
                }
            }
            Mode::Filter(m) => {
                let max = (1 << bd) - 1;
                for y in (0..h).step_by(2) {
                    for x in (0..w).step_by(4) {
                        let mut q = [0i32; 7];
                        for i in 0..5 {
                            q[i] = if y == 0 {
                                self.a[O + x + i - 1]
                            } else if x == 0 && i == 0 {
                                l[y - 1]
                            } else {
                                dst[(y - 1) * st + x + i - 1]
                            } as i32;
                        }
                        for i in 0..2 {
                            q[5 + i] = if x == 0 { l[y + i] } else { dst[(y + i) * st + x - 1] } as i32;
                        }
                        for (k, t) in FILTER_INTRA[m].iter().enumerate() {
                            let s: i32 = t.iter().zip(&q).map(|(&t, q)| t as i32 * q).sum();
                            let v = if s < 0 { -((8 - s) >> 4) } else { (s + 8) >> 4 };
                            dst[(y + (k >> 2)) * st + x + (k & 3)] = v.clamp(0, max) as u16;
                        }
                    }
                }
            }
        }
    }

    fn dir(&mut self, dst: &mut [u16], st: usize, at: &At, ang: i32, smooth: Option<bool>, bd: u32) {
        let (w, h) = (at.w, at.h);
        if ang == 90 {
            for r in dst.chunks_mut(st).take(h) {
                r[..w].copy_from_slice(&self.a[O..O + w]);
            }
            return;
        }
        if ang == 180 {
            for (i, r) in dst.chunks_mut(st).take(h).enumerate() {
                r[..w].fill(self.l[O + i]);
            }
            return;
        }
        let (mut ua, mut ul) = (false, false);
        if let Some(sm) = smooth {
            if ang > 90 && ang < 180 && w + h >= 24 {
                let v = (self.l[O] as u32 * 5 + self.a[O - 1] as u32 * 6 + self.a[O] as u32 * 5 + 8) >> 4;
                self.a[O - 1] = v as u16;
                self.l[O - 1] = v as u16;
            }
            if at.above {
                let n = w.min(at.max_x + 1 - at.x) + if ang < 90 { h } else { 0 } + 1;
                soften(&mut self.a, n, strength(w + h, sm, (ang - 90).abs()));
            }
            if at.left {
                let n = h.min(at.max_y + 1 - at.y) + if ang > 180 { w } else { 0 } + 1;
                soften(&mut self.l, n, strength(w + h, sm, (ang - 180).abs()));
            }
            let up = |d: i32| d > 0 && d < 40 && w + h <= if sm { 8 } else { 16 };
            ua = up((ang - 90).abs());
            ul = up((ang - 180).abs());
            if ua {
                double(&mut self.a, w + if ang < 90 { h } else { 0 }, bd);
            }
            if ul {
                double(&mut self.l, h + if ang > 180 { w } else { 0 }, bd);
            }
        }
        let (ua, ul) = (ua as i32, ul as i32);
        let mix = |e: &[u16; N], b: i32, s: i32| {
            let k = (b + O as i32) as usize;
            ((e[k] as i32 * (32 - s) + e[k + 1] as i32 * s + 16) >> 5) as u16
        };
        if ang < 90 {
            let dx = DR_DERIV[ang as usize] as i32;
            let max = ((w + h - 1) as i32) << ua;
            for (i, r) in dst.chunks_mut(st).take(h).enumerate() {
                let r = &mut r[..w];
                let idx = (i as i32 + 1) * dx;
                let (b0, s) = (idx >> (6 - ua), (idx << ua >> 1) & 31);
                let n = ((max - b0 + (1 << ua) - 1) >> ua).clamp(0, w as i32) as usize;
                if ua == 0 {
                    let e = &self.a[O + b0.min(max) as usize..][..n + 1];
                    for j in 0..n {
                        r[j] = ((e[j] as u32 * (32 - s) as u32 + e[j + 1] as u32 * s as u32 + 16) >> 5) as u16;
                    }
                } else {
                    for (j, o) in r[..n].iter_mut().enumerate() {
                        *o = mix(&self.a, b0 + 2 * j as i32, s);
                    }
                }
                r[n..].fill(self.a[O + max as usize]);
            }
        } else if ang < 180 {
            let dx = DR_DERIV[180 - ang as usize] as i32;
            let dy = DR_DERIV[ang as usize - 90] as i32;
            for (i, r) in dst.chunks_mut(st).take(h).enumerate() {
                let i = i as i32;
                for (j, o) in r[..w].iter_mut().enumerate() {
                    let j = j as i32;
                    let idx = (j << 6) - (i + 1) * dx;
                    let b = idx >> (6 - ua);
                    *o = if b >= -(1 << ua) {
                        mix(&self.a, b, (idx << ua >> 1) & 31)
                    } else {
                        let idx = (i << 6) - (j + 1) * dy;
                        mix(&self.l, idx >> (6 - ul), (idx << ul >> 1) & 31)
                    };
                }
            }
        } else {
            let dy = DR_DERIV[270 - ang as usize] as i32;
            for j in 0..w {
                let idx = (j as i32 + 1) * dy;
                let (b, s) = (idx >> (6 - ul), (idx << ul >> 1) & 31);
                for i in 0..h {
                    dst[i * st + j] = mix(&self.l, b + ((i as i32) << ul), s);
                }
            }
        }
    }
}

fn strength(wh: usize, smooth: bool, d: i32) -> usize {
    let pick = |t: [i32; 3]| t.iter().rposition(|&x| d >= x).map_or(0, |i| i + 1);
    const NO: i32 = 999;
    if !smooth {
        pick(match wh {
            0..=8 => [56, NO, NO],
            9..=16 => [40, NO, NO],
            17..=24 => [8, 16, 32],
            25..=32 => [0, 4, 32],
            _ => return 3,
        })
    } else {
        pick(match wh {
            0..=8 => [40, 64, NO],
            9..=16 => [20, 48, NO],
            17..=24 => [NO, NO, 4],
            _ => return 3,
        })
    }
}

/// Filtro a cinque prese sui campioni `-1..n - 1`.
fn soften(e: &mut [u16; N], n: usize, k: usize) {
    if k == 0 {
        return;
    }
    let t = [[0, 4, 8, 4, 0], [0, 5, 6, 5, 0], [2, 4, 4, 4, 2]][k - 1];
    let src = *e;
    let g = |i: usize| src[O - 1 + i] as u32;
    for i in 1..n {
        let at = |j: usize| g((i + j).saturating_sub(2).min(n - 1));
        e[O - 1 + i] = ((t[0] * (at(0) + at(4)) + t[1] * (at(1) + at(3)) + t[2] * at(2) + 8) >> 4) as u16;
    }
}

/// Raddoppia la densità dei campioni.
fn double(e: &mut [u16; N], n: usize, bd: u32) {
    let mut d = [0i32; 20];
    d[0] = e[O - 1] as i32;
    for i in 0..=n {
        d[i + 1] = e[O - 1 + i] as i32;
    }
    d[n + 2] = d[n + 1];
    e[O - 2] = d[0] as u16;
    for i in 0..n {
        let s = (9 * (d[i + 1] + d[i + 2]) - d[i] - d[i + 3] + 8) >> 4;
        e[O + 2 * i - 1] = s.clamp(0, (1 << bd) - 1) as u16;
        e[O + 2 * i] = d[i + 2] as u16;
    }
}

/// Croma dalla luma: aggiunge ai campioni già predetti la parte variabile della luma. `max`: luma pronta fin qui.
#[allow(clippy::too_many_arguments)]
pub fn cfl(luma: &[u16], lst: usize, max: (usize, usize), ss: (usize, usize), dst: &mut [u16], st: usize, x: usize, y: usize, w: usize, h: usize, alpha: i32, bd: u32) {
    let mut ac = [0i16; 32 * 32];
    let mut sum = 0i32;
    for i in 0..h {
        let ly = ((y + i) << ss.1).min(max.1 - (1 << ss.1));
        for j in 0..w {
            let lx = ((x + j) << ss.0).min(max.0 - (1 << ss.0));
            let mut t = 0;
            for dy in 0..=ss.1 {
                for dx in 0..=ss.0 {
                    t += luma[(ly + dy) * lst + lx + dx] as i32;
                }
            }
            let v = t << (3 - ss.0 - ss.1);
            ac[i * 32 + j] = v as i16;
            sum += v;
        }
    }
    let n = (w * h) as i32;
    let avg = (sum + (n >> 1)) >> n.trailing_zeros();
    let top = (1 << bd) - 1;
    for i in 0..h {
        for (p, &l) in dst[(y + i) * st + x..][..w].iter_mut().zip(&ac[i * 32..]) {
            let s = alpha * (l as i32 - avg);
            let s = if s < 0 { -((32 - s) >> 6) } else { (s + 32) >> 6 };
            *p = (*p as i32 + s).clamp(0, top) as u16;
        }
    }
}
