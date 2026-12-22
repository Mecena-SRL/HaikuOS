//! Predizione dei vettori: vicini, campo temporale, campioni per la deformazione (sezioni 7.9 e 7.10).
use super::inter;
use super::obu::{Gm, Hdr, Seq, KEY, INTRA_ONLY};
use super::tile::{dims, Mi, Tile, BH, BW, GLOBAL2, GLOBALMV, NEWMV};
use super::Slot;
use alloc::{vec, vec::Vec};

/// Riga e colonna in ottavi di campione.
pub type Mv = [i16; 2];

/// Vettore salvato per i fotogrammi seguenti (uno ogni 8×8).
#[derive(Clone, Copy, Default)]
pub struct MfMv {
    pub mv: Mv,
    pub r: u8,
}

/// Vettore proiettato sul fotogramma in corso con la distanza che copriva (0: assente).
#[derive(Clone, Copy, Default)]
pub struct Proj {
    mv: Mv,
    dist: i8,
}

pub struct Stack {
    pub mv: [[Mv; 2]; 12],
    w: [u32; 12],
    pub n: usize,
    pub global: [Mv; 2],
    pub new_ctx: usize,
    pub ref_ctx: usize,
    pub zero_ctx: usize,
    pub drl: [usize; 12],
    fresh: bool,
    found: bool,
    pub samples: usize,
    scanned: usize,
    cand: [[i32; 4]; 8],
}

impl Stack {
    pub fn new() -> Self {
        Stack {
            mv: [[[0; 2]; 2]; 12],
            w: [0; 12],
            n: 0,
            global: [[0; 2]; 2],
            new_ctx: 0,
            ref_ctx: 0,
            zero_ctx: 0,
            drl: [0; 12],
            fresh: false,
            found: false,
            samples: 0,
            scanned: 0,
            cand: [[0; 4]; 8],
        }
    }

    fn push(&mut self, mv: [Mv; 2], w: u32) {
        if let Some(i) = self.mv[..self.n].iter().position(|m| *m == mv) {
            self.w[i] += w;
        } else if self.n < 8 {
            self.mv[self.n] = mv;
            self.w[self.n] = w;
            self.n += 1;
        }
    }

    fn sort(&mut self, a: usize, b: usize) {
        for i in a + 1..b {
            let mut j = i;
            while j > a && self.w[j - 1] < self.w[j] {
                self.w.swap(j - 1, j);
                self.mv.swap(j - 1, j);
                j -= 1;
            }
        }
    }
}

const DIV: [i32; 32] = [
    0, 16384, 8192, 5461, 4096, 3276, 2730, 2340, 2048, 1820, 1638, 1489, 1365, 1260, 1170, 1092, 1024, 963, 910, 862, 819, 780, 744, 712, 682, 655, 630, 606, 585, 564, 546, 528,
];

fn project(mv: Mv, num: i32, den: i32) -> Mv {
    let k = num.clamp(-31, 31) * DIV[den.clamp(0, 31) as usize];
    mv.map(|v| {
        let x = v as i32 * k;
        let r = if x < 0 { -((8192 - x) >> 14) } else { (x + 8192) >> 14 };
        r.clamp(-16383, 16383) as i16
    })
}

/// Campo di moto stimato dai vettori salvati nei riferimenti.
pub fn field(h: &Hdr, s: &Seq, slots: &[Option<Slot>; 8]) -> Vec<Proj> {
    let (w, hh) = (h.mi_cols >> 1, h.mi_rows >> 1);
    let mut f = vec![Proj::default(); w * hh];
    let slot = |r: usize| slots[h.refs[r - 1] as usize].as_ref();
    let mut run = |src: usize, dir: i32| -> bool {
        let Some(sl) = slot(src) else { return false };
        let o = &sl.hdr;
        if o.mi_rows != h.mi_rows || o.mi_cols != h.mi_cols || o.kind == KEY || o.kind == INTRA_ONLY || sl.mvs.len() < w * hh {
            return false;
        }
        let to_cur = s.dist(h.hints[src], h.hint);
        if to_cur.abs() > 31 {
            return true;
        }
        let off: [i32; 8] = core::array::from_fn(|r| s.dist(h.hints[src], o.hints[r]));
        for y in 0..hh {
            for x in 0..w {
                let m = sl.mvs[y * w + x];
                let d = off[m.r as usize & 7];
                if m.r == 0 || d <= 0 || d > 31 {
                    continue;
                }
                let p = project(m.mv, to_cur * dir, d);
                let step = |v: i16| if v >= 0 { v as i32 >> 6 } else { -(-(v as i32) >> 6) };
                let (py, px) = (y as i32 + dir * step(p[0]), x as i32 + dir * step(p[1]));
                let (by, bx) = ((y & !7) as i32, (x & !7) as i32);
                if py < by || py >= (by + 8).min(hh as i32) || px < 0 || px >= w as i32 || px < bx - 8 || px >= bx + 16 {
                    continue;
                }
                f[py as usize * w + px as usize] = Proj { mv: m.mv, dist: d as i8 };
            }
        }
        true
    };
    if slot(1).is_some_and(|l| l.hdr.hints[7] != h.hints[4]) {
        run(1, -1);
    }
    let mut left = 1;
    for (r, always) in [(5, true), (6, true), (7, false)] {
        if s.dist(h.hints[r], h.hint) > 0 && (always || left >= 0) && run(r, 1) {
            left -= 1;
        }
    }
    if left >= 0 {
        run(2, -1);
    }
    f
}

/// Vettori da conservare per i fotogrammi seguenti.
pub fn keep(h: &Hdr, s: &Seq, mi: &[Mi], mst: usize) -> Vec<MfMv> {
    let past: [bool; 8] = core::array::from_fn(|r| r > 0 && s.dist(h.hints[r], h.hint) < 0);
    let mut out = Vec::with_capacity((h.mi_cols >> 1) * (h.mi_rows >> 1));
    for y in (1..h.mi_rows).step_by(2) {
        let row = &mi[y * mst..][..h.mi_cols];
        out.extend(row.iter().skip(1).step_by(2).map(|m| {
            let mut o = MfMv::default();
            for l in 0..2 {
                let r = m.refs[l];
                if r > 0 && past[r as usize] && m.mv[l].iter().all(|v| v.unsigned_abs() <= 4095) {
                    o = MfMv { mv: m.mv[l], r: r as u8 };
                }
            }
            o
        }));
    }
    out
}

fn lower(h: &Hdr, mv: Mv) -> Mv {
    if h.hp {
        return mv;
    }
    mv.map(|v| {
        if h.int_mv {
            let a = (v.abs() + 3) >> 3 << 3;
            if v > 0 {
                a
            } else {
                -a
            }
        } else {
            v - (v & 1) * v.signum()
        }
    })
}

fn has_new(m: u8) -> bool {
    m == NEWMV || (20..=23).contains(&m) || m == 25
}

impl Tile<'_> {
    fn global_mv(&self, r: usize, c: usize, bs: usize, rf: i8) -> Mv {
        let h = self.h;
        if rf <= 0 {
            return [0; 2];
        }
        let g = &h.gm[rf as usize];
        let mv = match h.gm_type[rf as usize] {
            0 => return [0; 2],
            1 => [(g[0] >> 13) as i16, (g[1] >> 13) as i16],
            _ => {
                let (bw, bh) = dims(bs);
                let (x, y) = ((c * 4 + bw / 2) as i32 - 1, (r * 4 + bh / 2) as i32 - 1);
                let xc = (g[2] - (1 << 16)).wrapping_mul(x).wrapping_add(g[3].wrapping_mul(y)).wrapping_add(g[0]);
                let yc = g[4].wrapping_mul(x).wrapping_add((g[5] - (1 << 16)).wrapping_mul(y)).wrapping_add(g[1]);
                let rs = |v: i32, s: u32| {
                    let v = v as i64;
                    let h = 1i64 << (s - 1);
                    (if v < 0 { -((h - v) >> s) } else { (v + h) >> s }) as i16
                };
                if h.hp {
                    [rs(yc, 13), rs(xc, 13)]
                } else {
                    [rs(yc, 14).wrapping_mul(2), rs(xc, 14).wrapping_mul(2)]
                }
            }
        };
        lower(h, mv)
    }

    /// Aggiunge il vicino in (`r`,`c`) se usa gli stessi riferimenti.
    fn add(&mut self, r: usize, c: usize, refs: [i8; 2], w: u32) {
        let m = self.mi[r * self.mst + c];
        if !m.inter {
            return;
        }
        let h = self.h;
        let warped = |i: usize| h.gm_type[refs[i].max(0) as usize] > 1;
        let large = BW[m.bs as usize].min(BH[m.bs as usize]) > 0;
        let st = &mut self.stack;
        if refs[1] > 0 {
            if m.refs == refs {
                let mv = core::array::from_fn(|i| if m.mode == GLOBAL2 && warped(i) { st.global[i] } else { lower(h, m.mv[i]) });
                st.found = true;
                st.fresh |= has_new(m.mode);
                st.push(mv, w);
            }
            return;
        }
        for l in 0..2 {
            if m.refs[l] == refs[0] {
                let mv = if (m.mode == GLOBALMV || m.mode == GLOBAL2) && warped(0) && large { st.global[0] } else { lower(h, m.mv[l]) };
                st.found = true;
                st.fresh |= has_new(m.mode);
                st.push([mv, [0; 2]], w);
            }
        }
    }

    fn scan_row(&mut self, r: usize, c: usize, bw: usize, refs: [i8; 2], d: usize) -> bool {
        self.stack.found = false;
        let end = bw.min(self.h.mi_cols - c).min(16);
        let (dr, dc) = if d > 1 { (d - (r & 1), 1 - (c & 1)) } else { (d, 0) };
        let mut i = 0;
        while i < end {
            let (y, x) = (r as isize - dr as isize, c + dc + i);
            if !self.inside(y, x as isize) {
                break;
            }
            let y = y as usize;
            let mut n = bw.min(1 << BW[self.mi[y * self.mst + x].bs as usize]);
            if d > 1 {
                n = n.max(2);
            }
            if bw >= 16 {
                n = n.max(4);
            }
            self.add(y, x, refs, 2 * n as u32);
            i += n;
        }
        self.stack.found
    }

    fn scan_col(&mut self, r: usize, c: usize, bh: usize, refs: [i8; 2], d: usize) -> bool {
        self.stack.found = false;
        let end = bh.min(self.h.mi_rows - r).min(16);
        let (dc, dr) = if d > 1 { (d - (c & 1), 1 - (r & 1)) } else { (d, 0) };
        let mut i = 0;
        while i < end {
            let (y, x) = (r + dr + i, c as isize - dc as isize);
            if !self.inside(y as isize, x) {
                break;
            }
            let x = x as usize;
            let mut n = bh.min(1 << BH[self.mi[y * self.mst + x].bs as usize]);
            if d > 1 {
                n = n.max(2);
            }
            if bh >= 16 {
                n = n.max(4);
            }
            self.add(y, x, refs, 2 * n as u32);
            i += n;
        }
        self.stack.found
    }

    fn known(&self, r: isize, c: isize) -> bool {
        self.inside(r, c) && self.mi[r as usize * self.mst + c as usize].refs[0] != -2
    }

    fn scan_point(&mut self, r: isize, c: isize, refs: [i8; 2]) -> bool {
        self.stack.found = false;
        if self.known(r, c) {
            self.add(r as usize, c as usize, refs, 4);
        }
        self.stack.found
    }

    fn temporal(&mut self, r: usize, c: usize, dr: isize, dc: isize, refs: [i8; 2]) {
        let origin = (dr, dc) == (0, 0);
        let (y, x) = ((r as isize + dr) | 1, (c as isize + dc) | 1);
        if !self.inside(y, x) {
            return;
        }
        if origin {
            self.stack.zero_ctx = 1;
        }
        let p = self.field[(y as usize >> 1) * (self.h.mi_cols >> 1) + (x as usize >> 1)];
        if p.dist == 0 {
            return;
        }
        let comp = refs[1] > 0;
        let mv = core::array::from_fn(|i| {
            if i == 1 && !comp {
                return [0; 2];
            }
            let d = self.s.dist(self.h.hint, self.h.hints[refs[i] as usize & 7]);
            lower(self.h, project(p.mv, d, p.dist as i32))
        });
        let st = &mut self.stack;
        if origin {
            let far = |i: usize| (0..2).any(|k: usize| (mv[i][k] as i32 - st.global[i][k] as i32).abs() >= 16);
            st.zero_ctx = (far(0) || (comp && far(1))) as usize;
        }
        st.push(mv, 2);
    }

    /// Lista dei vettori candidati per il blocco `m` in (`r`,`c`).
    pub fn find_stack(&mut self, r: usize, c: usize, m: &Mi) {
        let bs = m.bs as usize;
        let refs = m.refs;
        let comp = refs[1] > 0;
        let (bw, bh) = (1usize << BW[bs], 1usize << BH[bs]);
        let global = [self.global_mv(r, c, bs, refs[0]), if comp { self.global_mv(r, c, bs, refs[1]) } else { [0; 2] }];
        let st = &mut self.stack;
        st.global = global;
        st.n = 0;
        st.fresh = false;
        st.zero_ctx = 0;
        let (ri, ci) = (r as isize, c as isize);
        let mut up = self.scan_row(r, c, bw, refs, 1);
        let mut left = self.scan_col(r, c, bh, refs, 1);
        if bw.max(bh) <= 16 {
            up |= self.scan_point(ri - 1, ci + bw as isize, refs);
        }
        let close = up as usize + left as usize;
        let near = self.stack.n;
        let fresh = self.stack.fresh as usize;
        self.stack.w[..near].iter_mut().for_each(|w| *w += 640);
        if self.h.ref_mvs && !self.field.is_empty() {
            let (sw, sh) = (if bw >= 16 { 4 } else { 2 }, if bh >= 16 { 4 } else { 2 });
            for y in (0..bh.min(16)).step_by(sh) {
                for x in (0..bw.min(16)).step_by(sw) {
                    self.temporal(r, c, y as isize, x as isize, refs);
                }
            }
            if (2..16).contains(&bw) && (2..16).contains(&bh) {
                let (w, h) = (bw as isize, bh as isize);
                for (y, x) in [(h, -2), (h, w), (h - 2, w)] {
                    let (a, b) = ((ri & 15) + y, (ci & 15) + x);
                    if (0..16).contains(&a) && (0..16).contains(&b) {
                        self.temporal(r, c, y, x, refs);
                    }
                }
            }
        }
        up |= self.scan_point(ri - 1, ci - 1, refs);
        up |= self.scan_row(r, c, bw, refs, 3);
        left |= self.scan_col(r, c, bh, refs, 3);
        if bh > 1 {
            up |= self.scan_row(r, c, bw, refs, 5);
        }
        if bw > 1 {
            left |= self.scan_col(r, c, bh, refs, 5);
        }
        let total = up as usize + left as usize;
        let n = self.stack.n;
        self.stack.sort(0, near);
        self.stack.sort(near, n);
        if n < 2 {
            self.extra(r, c, bw, bh, refs);
        }
        let st = &mut self.stack;
        for i in 0..st.n {
            st.drl[i] = if i + 1 >= st.n {
                0
            } else if st.w[i] < 640 {
                2
            } else {
                (st.w[i + 1] < 640) as usize
            };
        }
        let edge = |at: usize, len: usize, total: usize| {
            let b = 128 + len as i32 * 32;
            (-(at as i32 * 32) - b, (total as i32 - len as i32 - at as i32) * 32 + b)
        };
        let lim = [edge(r, bh, self.h.mi_rows), edge(c, bw, self.h.mi_cols)];
        for e in &mut st.mv[..st.n] {
            for mv in &mut e[..1 + comp as usize] {
                for k in 0..2 {
                    mv[k] = (mv[k] as i32).clamp(lim[k].0, lim[k].1) as i16;
                }
            }
        }
        (st.new_ctx, st.ref_ctx) = match close {
            0 => (total.min(1), total),
            1 => (3 - fresh, 2 + total),
            _ => (5 - fresh, 5),
        };
    }

    /// Completa la lista con vicini che usano altri riferimenti, poi col moto globale.
    fn extra(&mut self, r: usize, c: usize, bw: usize, bh: usize, refs: [i8; 2]) {
        let comp = refs[1] > 0;
        let n = bw.min(16).min(self.h.mi_cols - c).min(bh.min(16).min(self.h.mi_rows - r));
        let (mut same, mut diff) = ([[[0i16; 2]; 2]; 2], [[[0i16; 2]; 2]; 2]);
        let (mut ns, mut nd) = ([0; 2], [0; 2]);
        let bias = &self.h.sign_bias;
        let flip = |mv: Mv, a: i8, b: i8| if bias[a as usize & 7] != bias[b as usize & 7] { mv.map(|v| -v) } else { mv };
        for left in [false, true] {
            let mut i = 0;
            while i < n && self.stack.n < 2 {
                let (y, x) = if left { (r + i, c.wrapping_sub(1)) } else { (r.wrapping_sub(1), c + i) };
                if !self.inside(y as isize, x as isize) {
                    break;
                }
                let m = self.mi[y * self.mst + x];
                for l in 0..2 {
                    let rf = m.refs[l];
                    if rf <= 0 {
                        continue;
                    }
                    if !comp {
                        let mv = [flip(m.mv[l], rf, refs[0]), [0; 2]];
                        let st = &mut self.stack;
                        if !st.mv[..st.n].contains(&mv) {
                            st.mv[st.n] = mv;
                            st.w[st.n] = 2;
                            st.n += 1;
                        }
                        continue;
                    }
                    for k in 0..2 {
                        if rf == refs[k] && ns[k] < 2 {
                            same[k][ns[k]] = m.mv[l];
                            ns[k] += 1;
                        } else if nd[k] < 2 {
                            diff[k][nd[k]] = flip(m.mv[l], rf, refs[k]);
                            nd[k] += 1;
                        }
                    }
                }
                i += 1 << if left { BH[m.bs as usize] } else { BW[m.bs as usize] };
            }
        }
        let st = &mut self.stack;
        if !comp {
            for i in st.n..2 {
                st.mv[i] = [st.global[0], [0; 2]];
            }
            return;
        }
        let mut both = [[[0i16; 2]; 2]; 2];
        for k in 0..2 {
            let all = same[k][..ns[k]].iter().chain(&diff[k][..nd[k]]).chain([&st.global[k]; 2]);
            for (i, mv) in all.take(2).enumerate() {
                both[i][k] = *mv;
            }
        }
        if st.n == 1 {
            st.mv[1] = both[(both[0] == st.mv[0]) as usize];
        } else {
            st.mv[..2].copy_from_slice(&both);
            st.w[0] = 2;
        }
        st.w[1] = 2;
        st.n = 2;
    }

    /// Ci sono vicini utili alla predizione sovrapposta.
    pub fn overlappable(&self, r: usize, c: usize, bs: usize) -> bool {
        let bs = (1usize << BW[bs], 1usize << BH[bs]);
        let hit = |r: usize, c: usize| self.mi[r * self.mst + c].refs[0] > 0;
        (r > self.t.r0 && (c..(c + bs.0).min(self.h.mi_cols)).step_by(2).any(|x| hit(r - 1, x | 1)))
            || (c > self.t.c0 && (r..(r + bs.1).min(self.h.mi_rows)).step_by(2).any(|y| hit(y | 1, c - 1)))
    }

    fn sample(&mut self, r: isize, c: isize, bs: usize, rf: i8, mv: Mv) {
        if self.stack.scanned >= 8 || !self.known(r, c) {
            return;
        }
        let (r, c) = (r as usize, c as usize);
        let m = self.mi[r * self.mst + c];
        if m.refs != [rf, -1] {
            return;
        }
        let (w, h) = (1usize << BW[m.bs as usize], 1usize << BH[m.bs as usize]);
        let mid = |p: usize, n: usize| ((p & !(n - 1)) * 4 + n * 2) as i32 - 1;
        let (y, x) = (mid(r, h), mid(c, w));
        let (bw, bh) = dims(bs);
        let lim = bw.max(bh).clamp(16, 112) as i32;
        let v = m.mv[0];
        let ok = (v[0] as i32 - mv[0] as i32).abs() + (v[1] as i32 - mv[1] as i32).abs() <= lim;
        let st = &mut self.stack;
        st.scanned += 1;
        if !ok && st.scanned > 1 {
            return;
        }
        st.cand[st.samples] = [y * 8, x * 8, y * 8 + v[0] as i32, x * 8 + v[1] as i32];
        st.samples += ok as usize;
    }

    /// Raccoglie i vicini con lo stesso riferimento per stimare la deformazione.
    pub fn find_samples(&mut self, r: usize, c: usize, bs: usize, rf: i8, mv: Mv) {
        self.stack.samples = 0;
        self.stack.scanned = 0;
        let (bw, bh) = (1usize << BW[bs], 1usize << BH[bs]);
        let (ri, ci) = (r as isize, c as isize);
        let (mut corner, mut right) = (true, true);
        if r > self.t.r0 {
            let w = |s: &Self, x: usize| 1usize << BW[s.mi[(r - 1) * s.mst + x].bs as usize];
            let n = w(self, c);
            if bw <= n {
                let off = c & (n - 1);
                corner &= off == 0;
                right &= n - off <= bw;
                self.sample(ri - 1, ci, bs, rf, mv);
            } else {
                let mut i = 0;
                while i < bw.min(self.h.mi_cols - c) {
                    let step = bw.min(w(self, c + i));
                    self.sample(ri - 1, ci + i as isize, bs, rf, mv);
                    i += step;
                }
            }
        }
        if c > self.t.c0 {
            let h = |s: &Self, y: usize| 1usize << BH[s.mi[y * s.mst + c - 1].bs as usize];
            let n = h(self, r);
            if bh <= n {
                corner &= r & (n - 1) == 0;
                self.sample(ri, ci - 1, bs, rf, mv);
            } else {
                let mut i = 0;
                while i < bh.min(self.h.mi_rows - r) {
                    let step = bh.min(h(self, r + i));
                    self.sample(ri + i as isize, ci - 1, bs, rf, mv);
                    i += step;
                }
            }
        }
        if corner {
            self.sample(ri - 1, ci - 1, bs, rf, mv);
        }
        if right && bw.max(bh) <= 16 {
            self.sample(ri - 1, ci + bw as isize, bs, rf, mv);
        }
        if self.stack.samples == 0 && self.stack.scanned > 0 {
            self.stack.samples = 1;
        }
    }

    pub fn local_warp(&self, r: usize, c: usize, bs: usize, mv: Mv) -> Option<(Gm, [i32; 4])> {
        let (bw, bh) = dims(bs);
        let g = inter::estimate(&self.stack.cand[..self.stack.samples], mv, ((r * 4 + bh / 2) as i32 - 1, (c * 4 + bw / 2) as i32 - 1))?;
        Some((g, inter::shear(&g)?))
    }
}
