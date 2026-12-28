//! I programmi dei font dentro un PDF: TrueType, CFF (Type1C, CID) e Type1. Ogni glifo diventa
//! un tracciato in unità di testo (1 = il corpo).
use crate::names;
use crate::obj::{Lex, Obj};
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use hdraw::raster::Seg;

fn be(d: &[u8], o: usize, n: usize) -> usize {
    d.get(o..o + n).map_or(0, |s| s.iter().fold(0, |a, &b| a << 8 | b as usize))
}
fn u16_(d: &[u8], o: usize) -> u16 {
    be(d, o, 2) as u16
}
fn i16_(d: &[u8], o: usize) -> f32 {
    u16_(d, o) as i16 as f32
}

/// Tracciato trasformato: (x, y) → (a x + c y + e, b x + d y + f).
pub fn apply(m: &[f32; 6], x: f32, y: f32) -> (f32, f32) {
    (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
}

pub struct TrueType {
    d: Vec<u8>,
    loca: usize,
    glyf: usize,
    long: bool,
    scale: f32,
    hmtx: usize,
    hn: usize,
    /// (piattaforma, codifica, posizione) delle sottotabelle cmap.
    cmaps: Vec<(u16, u16, usize)>,
}

impl TrueType {
    pub fn parse(d: Vec<u8>) -> Option<TrueType> {
        let table = |t: &[u8]| (0..u16_(&d, 4) as usize).map(|i| 12 + 16 * i).find(|&r| d.get(r..r + 4) == Some(t)).map(|r| be(&d, r + 8, 4));
        let (head, loca, glyf) = (table(b"head")?, table(b"loca")?, table(b"glyf")?);
        let cmaps = table(b"cmap").map_or(Vec::new(), |c| (0..u16_(&d, c + 2) as usize).map(|i| c + 4 + 8 * i).map(|r| (u16_(&d, r), u16_(&d, r + 2), c + be(&d, r + 4, 4))).collect());
        let (hmtx, hn) = (table(b"hmtx").unwrap_or(0), table(b"hhea").map_or(0, |h| u16_(&d, h + 34) as usize));
        let (long, upem) = (u16_(&d, head + 50) != 0, u16_(&d, head + 18).max(16));
        Some(TrueType { loca, glyf, long, scale: 1.0 / upem as f32, hmtx, hn, cmaps, d })
    }

    pub fn advance(&self, gid: u32) -> f32 {
        if self.hn == 0 {
            return 0.5;
        }
        u16_(&self.d, self.hmtx + 4 * (gid as usize).min(self.hn - 1)) as f32 * self.scale
    }

    fn lookup(&self, at: usize, c: u32) -> u32 {
        let d = &self.d;
        match u16_(d, at) {
            0 => d.get(at + 6 + c as usize).copied().filter(|_| c < 256).unwrap_or(0) as u32,
            6 => {
                let first = u16_(d, at + 6) as u32;
                if c >= first && c - first < u16_(d, at + 8) as u32 {
                    u16_(d, at + 10 + 2 * (c - first) as usize) as u32
                } else {
                    0
                }
            }
            4 => {
                let n = u16_(d, at + 6) as usize;
                for i in (0..n).step_by(2) {
                    if c > u16_(d, at + 14 + i) as u32 {
                        continue;
                    }
                    let start = u16_(d, at + 16 + n + i) as u32;
                    if c < start {
                        return 0;
                    }
                    let (delta, ro_at) = (u16_(d, at + 16 + 2 * n + i), at + 16 + 3 * n + i);
                    let ro = u16_(d, ro_at) as usize;
                    if ro == 0 {
                        return (c as u16).wrapping_add(delta) as u32;
                    }
                    let g = u16_(d, ro_at + ro + 2 * (c - start) as usize);
                    return if g == 0 { 0 } else { g.wrapping_add(delta) as u32 };
                }
                0
            }
            12 => (0..be(d, at + 12, 4).min(10_000))
                .map(|i| at + 16 + 12 * i)
                .find(|&g| (be(d, g, 4) as u32..=be(d, g + 4, 4) as u32).contains(&c))
                .map_or(0, |g| be(d, g + 8, 4) as u32 + c - be(d, g, 4) as u32),
            _ => 0,
        }
    }

    /// Il glifo di un carattere: per Unicode, o (font simbolici) per codice.
    pub fn gid(&self, ch: Option<char>, code: u32) -> u32 {
        for &(p, e, at) in &self.cmaps {
            let g = match (p, e) {
                (3, 1 | 10) | (0, _) => ch.map_or(0, |c| self.lookup(at, c as u32)),
                (3, 0) => [code, 0xF000 + code].iter().map(|&c| self.lookup(at, c)).find(|&g| g != 0).unwrap_or(0),
                (1, 0) => self.lookup(at, code),
                _ => 0,
            };
            if g != 0 {
                return g;
            }
        }
        0
    }

    pub fn outline(&self, gid: u32, out: &mut Vec<Seg>) {
        self.glyph(gid as usize, &[self.scale, 0.0, 0.0, self.scale, 0.0, 0.0], 0, out);
    }

    fn glyph(&self, g: usize, m: &[f32; 6], depth: u8, out: &mut Vec<Seg>) {
        let d = &self.d;
        let at = |i: usize| if self.long { be(d, self.loca + 4 * i, 4) } else { 2 * be(d, self.loca + 2 * i, 2) };
        let (s, e) = (at(g), at(g + 1));
        if e <= s || depth > 5 {
            return;
        }
        let p0 = self.glyf + s;
        let nc = u16_(d, p0) as i16;
        if nc < 0 {
            let mut p = p0 + 10;
            for _ in 0..64 {
                let (flags, idx) = (u16_(d, p), u16_(d, p + 2) as usize);
                p += 4;
                let (dx, dy) = if flags & 1 != 0 {
                    p += 4;
                    (i16_(d, p - 4), i16_(d, p - 2))
                } else {
                    p += 2;
                    (be(d, p - 2, 1) as i8 as f32, be(d, p - 1, 1) as i8 as f32)
                };
                let (dx, dy) = if flags & 2 != 0 { (dx, dy) } else { (0.0, 0.0) };
                let f = |k: usize| i16_(d, p + 2 * k) / 16384.0;
                let (a, b, c, e, skip) = if flags & 8 != 0 {
                    (f(0), 0.0, 0.0, f(0), 2)
                } else if flags & 0x40 != 0 {
                    (f(0), 0.0, 0.0, f(1), 4)
                } else if flags & 0x80 != 0 {
                    (f(0), f(1), f(2), f(3), 8)
                } else {
                    (1.0, 0.0, 0.0, 1.0, 0)
                };
                p += skip;
                let t = apply(m, dx, dy);
                let child = [m[0] * a + m[2] * b, m[1] * a + m[3] * b, m[0] * c + m[2] * e, m[1] * c + m[3] * e, t.0, t.1];
                self.glyph(idx, &child, depth + 1, out);
                if flags & 0x20 == 0 {
                    break;
                }
            }
            return;
        }
        let nc = nc as usize;
        let n = u16_(d, p0 + 8 + 2 * nc) as usize + 1;
        let mut p = p0 + 12 + 2 * nc + u16_(d, p0 + 10 + 2 * nc) as usize;
        let mut flags = Vec::with_capacity(n);
        while flags.len() < n && p < d.len() {
            let f = d[p];
            p += 1;
            flags.push(f);
            if f & 8 != 0 {
                let r = be(d, p, 1);
                p += 1;
                flags.extend(core::iter::repeat_n(f, r.min(n - flags.len())));
            }
        }
        let mut coord = |short: u8, same: u8| {
            let mut v = 0.0;
            flags
                .iter()
                .map(|&f| {
                    if f & short != 0 {
                        let dd = be(d, p, 1) as f32;
                        p += 1;
                        v += if f & same != 0 { dd } else { -dd };
                    } else if f & same == 0 {
                        v += i16_(d, p);
                        p += 2;
                    }
                    v
                })
                .collect::<Vec<f32>>()
        };
        let (xs, ys) = (coord(2, 16), coord(4, 32));
        let mut start = 0;
        for c in 0..nc {
            let end = (u16_(d, p0 + 10 + 2 * c) as usize + 1).min(flags.len());
            if end <= start {
                continue;
            }
            let pts: Vec<(f32, f32, bool)> = (start..end).map(|i| (xs[i], ys[i], flags[i] & 1 != 0)).collect();
            start = end;
            let len = pts.len();
            let mid = |a: (f32, f32, bool), b: (f32, f32, bool)| ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0, true);
            // Si parte da un punto sulla curva (anche implicito).
            let k = pts.iter().position(|p| p.2).unwrap_or(0);
            let first = if pts[k].2 { pts[k] } else { mid(pts[0], pts[len - 1]) };
            let a = apply(m, first.0, first.1);
            out.push(Seg::M(a.0, a.1));
            let mut ctl: Option<(f32, f32, bool)> = None;
            for i in 1..=len {
                let q = if i == len { first } else { pts[(k + i) % len] };
                match (ctl, q.2) {
                    (None, true) => {
                        let a = apply(m, q.0, q.1);
                        out.push(Seg::L(a.0, a.1));
                    }
                    (None, false) => ctl = Some(q),
                    (Some(c), on) => {
                        let e = if on { q } else { mid(c, q) };
                        let (a, b) = (apply(m, c.0, c.1), apply(m, e.0, e.1));
                        out.push(Seg::Q(a.0, a.1, b.0, b.1));
                        ctl = (!on).then_some(q);
                    }
                }
            }
            if let Some(c) = ctl {
                let (a, b) = (apply(m, c.0, c.1), apply(m, first.0, first.1));
                out.push(Seg::Q(a.0, a.1, b.0, b.1));
            }
            out.push(Seg::Z);
        }
    }
}

/// Voci di un INDEX del CFF e posizione dopo.
fn index(d: &[u8], at: usize) -> (Vec<(usize, usize)>, usize) {
    let n = be(d, at, 2);
    if n == 0 {
        return (Vec::new(), at + 2);
    }
    let os = be(d, at + 2, 1).clamp(1, 4);
    let base = at + 3 + os * (n + 1) - 1;
    let off = |i: usize| (base + be(d, at + 3 + os * i, os)).min(d.len());
    ((0..n).map(|i| (off(i), off(i + 1).max(off(i)))).collect(), off(n))
}

/// DICT del CFF: (operatore, operandi). Gli operatori a due byte sono 1200 + secondo.
fn dict(d: &[u8]) -> BTreeMap<u16, Vec<f32>> {
    let (mut m, mut st, mut i) = (BTreeMap::new(), Vec::new(), 0);
    while i < d.len() {
        let b = d[i];
        i += 1;
        match b {
            0..=21 => {
                let mut op = b as u16;
                if b == 12 {
                    op = 1200 + be(d, i, 1) as u16;
                    i += 1;
                }
                m.insert(op, core::mem::take(&mut st));
            }
            28 => (st.push(i16_(d, i)), i += 2).1,
            29 => (st.push(be(d, i, 4) as u32 as i32 as f32), i += 4).1,
            30 => {
                // Numero reale a mezzi byte.
                let mut s = alloc::string::String::new();
                'r: while i < d.len() {
                    let x = d[i];
                    i += 1;
                    for n in [x >> 4, x & 15] {
                        match n {
                            0..=9 => s.push((b'0' + n) as char),
                            10 => s.push('.'),
                            11 => s.push('e'),
                            12 => s.push_str("e-"),
                            14 => s.push('-'),
                            15 => break 'r,
                            _ => {}
                        }
                    }
                }
                st.push(s.parse().unwrap_or(0.0));
            }
            32..=246 => st.push(b as f32 - 139.0),
            247..=250 => (st.push(((b as i32 - 247) * 256 + be(d, i, 1) as i32 + 108) as f32), i += 1).1,
            251..=254 => (st.push((-(b as i32 - 251) * 256 - be(d, i, 1) as i32 - 108) as f32), i += 1).1,
            _ => {}
        }
    }
    m
}

pub struct Cff {
    d: Vec<u8>,
    chars: Vec<(usize, usize)>,
    gsubrs: Vec<(usize, usize)>,
    /// Sottoprogrammi locali di ogni dizionario privato (uno solo, o uno per FD nei CID).
    subrs: Vec<Vec<(usize, usize)>>,
    fdselect: Vec<u8>,
    /// Glifo → SID (o CID).
    charset: Vec<u16>,
    strings: Vec<(usize, usize)>,
    encoding: [u16; 256],
    matrix: [f32; 6],
    pub cid: bool,
}

impl Cff {
    pub fn parse(d: Vec<u8>) -> Option<Cff> {
        let d = if d.starts_with(b"OTTO") {
            // OpenType con contorni CFF: la tabella `CFF `.
            let r = (0..u16_(&d, 4) as usize).map(|i| 12 + 16 * i).find(|&r| d.get(r..r + 4) == Some(b"CFF "))?;
            d.get(be(&d, r + 8, 4)..)?.to_vec()
        } else {
            d
        };
        let (_, at) = index(&d, be(&d, 2, 1));
        let (tops, at) = index(&d, at);
        let (strings, at) = index(&d, at);
        let (gsubrs, _) = index(&d, at);
        let top = dict(d.get(tops.first()?.0..tops.first()?.1)?);
        let one = |k: u16| top.get(&k).and_then(|v| v.last()).map_or(0, |&v| v as usize);
        let chars = index(&d, one(17)).0;
        let n = chars.len();
        let private = |v: Option<&Vec<f32>>| -> Vec<(usize, usize)> {
            let Some(&[size, off]) = v.map(|v| v.as_slice()) else { return Vec::new() };
            let p = dict(d.get(off as usize..off as usize + size as usize).unwrap_or(&[]));
            p.get(&19).and_then(|s| s.last()).map_or(Vec::new(), |&s| index(&d, off as usize + s as usize).0)
        };
        let cid = top.contains_key(&1230);
        let mut fdselect = Vec::new();
        let subrs = if cid {
            let fs = one(1237);
            if be(&d, fs, 1) == 0 {
                fdselect = d.get(fs + 1..fs + 1 + n)?.to_vec();
            } else {
                for r in 0..be(&d, fs + 1, 2) {
                    let p = fs + 3 + 3 * r;
                    let (first, fd, next) = (be(&d, p, 2), be(&d, p + 2, 1) as u8, be(&d, p + 3, 2));
                    fdselect.extend(core::iter::repeat_n(fd, next.saturating_sub(first).min(n)));
                }
            }
            index(&d, one(1236)).0.iter().map(|&(a, b)| private(dict(&d[a..b]).get(&18))).collect()
        } else {
            alloc::vec![private(top.get(&18))]
        };
        let mut charset: Vec<u16> = alloc::vec![0];
        let cs = one(15);
        if cs <= 2 {
            charset.extend((1..n).map(|g| g as u16));
        } else {
            let fmt = be(&d, cs, 1);
            let mut p = cs + 1;
            while charset.len() < n && p < d.len() {
                let first = u16_(&d, p);
                p += 2;
                let left = match fmt {
                    1 => be(&d, p, 1),
                    2 => be(&d, p, 2),
                    _ => 0,
                };
                p += fmt.min(2);
                charset.extend((0..=left.min(n)).map(|k| first.wrapping_add(k as u16)));
            }
        }
        let mut encoding = [0u16; 256];
        let en = one(16);
        if en == 0 {
            for (c, e) in encoding.iter_mut().enumerate() {
                if let Some(n) = names::encoded(b"StandardEncoding", c as u8).and_then(names::name) {
                    let sid = names::CFF_STD.split(' ').position(|x| x == n);
                    *e = sid.and_then(|s| charset.iter().position(|&x| x as usize == s)).unwrap_or(0) as u16;
                }
            }
        } else if en > 1 {
            let fmt = be(&d, en, 1) & 127;
            if fmt == 0 {
                for g in 0..be(&d, en + 1, 1) {
                    encoding[be(&d, en + 2 + g, 1)] = g as u16 + 1;
                }
            } else {
                let mut g = 1;
                for r in 0..be(&d, en + 1, 1) {
                    let (first, left) = (be(&d, en + 2 + 2 * r, 1), be(&d, en + 3 + 2 * r, 1));
                    for c in first..=(first + left).min(255) {
                        encoding[c] = g;
                        g += 1;
                    }
                }
            }
        }
        let m = top.get(&1207).filter(|v| v.len() == 6).map_or([0.001, 0.0, 0.0, 0.001, 0.0, 0.0], |v| core::array::from_fn(|i| v[i]));
        // Nei CID la matrice del font è a volte 1 e sta nei sotto-dizionari.
        let m = if m[0] > 0.5 { [0.001, 0.0, 0.0, 0.001, 0.0, 0.0] } else { m };
        Some(Cff { chars, gsubrs, subrs, fdselect, charset, strings, encoding, matrix: m, cid, d })
    }

    fn sid_name(&self, sid: u16) -> &[u8] {
        match self.strings.get((sid as usize).wrapping_sub(391)) {
            Some(&(a, b)) => &self.d[a..b],
            None => names::CFF_STD.split(' ').nth(sid as usize).unwrap_or("").as_bytes(),
        }
    }

    pub fn gid_of_name(&self, n: &[u8]) -> u32 {
        self.charset.iter().position(|&s| self.sid_name(s) == n).unwrap_or(0) as u32
    }

    pub fn gid_of_code(&self, c: u32) -> u32 {
        self.encoding[c as usize & 255] as u32
    }

    pub fn gid_of_cid(&self, cid: u32) -> u32 {
        if !self.cid {
            return cid;
        }
        self.charset.iter().position(|&c| c as u32 == cid).unwrap_or(0) as u32
    }

    pub fn outline(&self, gid: u32, out: &mut Vec<Seg>) {
        let fd = self.fdselect.get(gid as usize).copied().unwrap_or(0) as usize;
        let local: Vec<&[u8]> = self.subrs.get(fd).map_or(Vec::new(), |v| v.iter().map(|&(a, b)| &self.d[a..b]).collect());
        let global: Vec<&[u8]> = self.gsubrs.iter().map(|&(a, b)| &self.d[a..b]).collect();
        if let Some(&(a, b)) = self.chars.get(gid as usize) {
            Pen::new(self.matrix, out, true, &local, &global).run(&self.d[a..b], 0);
        }
    }
}

/// Interprete delle istruzioni dei glifi Type1 e Type2.
struct Pen<'a, 'o> {
    m: [f32; 6],
    out: &'o mut Vec<Seg>,
    two: bool,
    local: &'a [&'a [u8]],
    global: &'a [&'a [u8]],
    st: Vec<f32>,
    x: f32,
    y: f32,
    stems: usize,
    width_done: bool,
    open: bool,
    /// Type1 `flex`: i punti messi da parte.
    flex: Option<Vec<(f32, f32)>>,
    ps: Vec<f32>,
}

impl<'a, 'o> Pen<'a, 'o> {
    fn new(m: [f32; 6], out: &'o mut Vec<Seg>, two: bool, local: &'a [&'a [u8]], global: &'a [&'a [u8]]) -> Self {
        Pen { m, out, two, local, global, st: Vec::new(), x: 0.0, y: 0.0, stems: 0, width_done: false, open: false, flex: None, ps: Vec::new() }
    }
    fn mv(&mut self, dx: f32, dy: f32) {
        self.x += dx;
        self.y += dy;
        if let Some(f) = &mut self.flex {
            f.push((self.x, self.y));
            return;
        }
        self.close();
        let p = apply(&self.m, self.x, self.y);
        self.out.push(Seg::M(p.0, p.1));
        self.open = true;
    }
    fn close(&mut self) {
        if self.open {
            self.out.push(Seg::Z);
            self.open = false;
        }
    }
    fn line(&mut self, dx: f32, dy: f32) {
        self.x += dx;
        self.y += dy;
        let p = apply(&self.m, self.x, self.y);
        self.out.push(Seg::L(p.0, p.1));
    }
    fn curve(&mut self, v: [f32; 6]) {
        let a = (self.x + v[0], self.y + v[1]);
        let b = (a.0 + v[2], a.1 + v[3]);
        (self.x, self.y) = (b.0 + v[4], b.1 + v[5]);
        let (a, b, c) = (apply(&self.m, a.0, a.1), apply(&self.m, b.0, b.1), apply(&self.m, self.x, self.y));
        self.out.push(Seg::C(a.0, a.1, b.0, b.1, c.0, c.1));
    }
    /// Il primo operando in più, nel Type2, è la larghezza.
    fn width(&mut self, n: usize) {
        if self.two && !self.width_done && self.st.len() > n {
            self.st.remove(0);
        }
        self.width_done = true;
    }
    fn arg(&self, i: usize) -> f32 {
        self.st.get(i).copied().unwrap_or(0.0)
    }

    /// Vero = fine del glifo.
    fn run(&mut self, c: &[u8], depth: u8) -> bool {
        let mut i = 0;
        while i < c.len() {
            let b = c[i];
            i += 1;
            match b {
                32..=246 => self.st.push(b as f32 - 139.0),
                247..=250 => (self.st.push(((b as i32 - 247) * 256 + be(c, i, 1) as i32 + 108) as f32), i += 1).1,
                251..=254 => (self.st.push((-(b as i32 - 251) * 256 - be(c, i, 1) as i32 - 108) as f32), i += 1).1,
                255 => {
                    let v = be(c, i, 4) as u32 as i32;
                    self.st.push(if self.two { v as f32 / 65536.0 } else { v as f32 });
                    i += 4;
                }
                28 if self.two => (self.st.push(i16_(c, i)), i += 2).1,
                1 | 3 | 18 | 23 => {
                    self.width(self.st.len() & !1);
                    self.stems += self.st.len() / 2;
                    self.st.clear();
                }
                19 | 20 => {
                    self.width(self.st.len() & !1);
                    self.stems += self.st.len() / 2;
                    i += self.stems.div_ceil(8);
                    self.st.clear();
                }
                4 => {
                    self.width(1);
                    self.mv(0.0, self.arg(0));
                    self.st.clear();
                }
                22 => {
                    self.width(1);
                    self.mv(self.arg(0), 0.0);
                    self.st.clear();
                }
                21 => {
                    self.width(2);
                    self.mv(self.arg(0), self.arg(1));
                    self.st.clear();
                }
                5 => {
                    for k in (0..self.st.len() / 2).map(|k| k * 2) {
                        self.line(self.arg(k), self.arg(k + 1));
                    }
                    self.st.clear();
                }
                6 | 7 => {
                    for k in 0..self.st.len() {
                        let v = self.arg(k);
                        if (k % 2 == 0) == (b == 6) {
                            self.line(v, 0.0);
                        } else {
                            self.line(0.0, v);
                        }
                    }
                    self.st.clear();
                }
                8 | 24 | 25 => {
                    let n = self.st.len();
                    let mut k = 0;
                    if b == 25 {
                        while k + 8 <= n {
                            self.line(self.arg(k), self.arg(k + 1));
                            k += 2;
                        }
                    }
                    while k + 6 <= n {
                        self.curve(core::array::from_fn(|j| self.arg(k + j)));
                        k += 6;
                    }
                    if b == 24 && k + 2 <= n {
                        self.line(self.arg(k), self.arg(k + 1));
                    }
                    self.st.clear();
                }
                26 | 27 => {
                    let n = self.st.len();
                    let mut k = n % 2;
                    let mut extra = if k == 1 { self.arg(0) } else { 0.0 };
                    while k + 4 <= n {
                        let v = [self.arg(k), self.arg(k + 1), self.arg(k + 2), self.arg(k + 3)];
                        self.curve(if b == 26 { [extra, v[0], v[1], v[2], 0.0, v[3]] } else { [v[0], extra, v[1], v[2], v[3], 0.0] });
                        extra = 0.0;
                        k += 4;
                    }
                    self.st.clear();
                }
                30 | 31 => {
                    let n = self.st.len();
                    let (mut k, mut horizontal) = (0, b == 31);
                    while k + 4 <= n {
                        let last = if n - k == 5 { self.arg(k + 4) } else { 0.0 };
                        let v = [self.arg(k), self.arg(k + 1), self.arg(k + 2), self.arg(k + 3)];
                        self.curve(if horizontal { [v[0], 0.0, v[1], v[2], last, v[3]] } else { [0.0, v[0], v[1], v[2], v[3], last] });
                        horizontal = !horizontal;
                        k += 4;
                    }
                    self.st.clear();
                }
                10 | 29 => {
                    let subs = if b == 10 { self.local } else { self.global };
                    let bias = if !self.two {
                        0
                    } else if subs.len() < 1240 {
                        107
                    } else if subs.len() < 33900 {
                        1131
                    } else {
                        32768
                    };
                    let k = self.st.pop().unwrap_or(0.0) as i32 + bias;
                    if depth < 10 {
                        if let Some(s) = subs.get(k.max(0) as usize) {
                            if self.run(s, depth + 1) {
                                return true;
                            }
                        }
                    }
                }
                11 => return false,
                9 if !self.two => {
                    self.close();
                    self.st.clear();
                }
                13 if !self.two => {
                    // hsbw: da dove parte il glifo.
                    self.x = self.arg(0);
                    self.st.clear();
                }
                14 => {
                    self.width(if self.st.len() >= 4 { 4 } else { 0 });
                    self.close();
                    return true;
                }
                12 => {
                    let op = be(c, i, 1);
                    i += 1;
                    match op {
                        // div
                        12 => {
                            let (b, a) = (self.st.pop().unwrap_or(1.0), self.st.pop().unwrap_or(0.0));
                            self.st.push(a / b);
                            continue;
                        }
                        // callothersubr: i 0-2 fanno il flex.
                        16 => {
                            let which = self.st.pop().unwrap_or(0.0) as i32;
                            let n = self.st.pop().unwrap_or(0.0).max(0.0) as usize;
                            let args = self.st.split_off(self.st.len().saturating_sub(n));
                            match which {
                                1 => self.flex = Some(Vec::new()),
                                0 => {
                                    if let Some(f) = self.flex.take().filter(|f| f.len() >= 7) {
                                        for k in [1, 4] {
                                            let p: [(f32, f32); 3] = [f[k], f[k + 1], f[k + 2]].map(|p| apply(&self.m, p.0, p.1));
                                            self.out.push(Seg::C(p[0].0, p[0].1, p[1].0, p[1].1, p[2].0, p[2].1));
                                        }
                                        (self.x, self.y) = f[6];
                                    }
                                    self.ps = alloc::vec![self.y, self.x];
                                }
                                2 => {}
                                _ => self.ps = args.into_iter().rev().collect(),
                            }
                            continue;
                        }
                        // pop
                        17 => {
                            let v = self.ps.pop().unwrap_or(0.0);
                            self.st.push(v);
                            continue;
                        }
                        33 => {}
                        // sbw
                        7 => self.x = self.arg(0),
                        // hflex, flex, hflex1, flex1
                        34..=37 => {
                            let a = |k: usize| self.st.get(k).copied().unwrap_or(0.0);
                            let (c1, c2) = match op {
                                34 => ([a(0), 0.0, a(1), a(2), a(3), 0.0], [a(4), 0.0, a(5), -a(2), a(6), 0.0]),
                                35 => (core::array::from_fn(a), core::array::from_fn(|k| a(k + 6))),
                                36 => ([a(0), a(1), a(2), a(3), a(4), 0.0], [a(5), 0.0, a(6), a(7), a(8), -(a(1) + a(3) + a(7))]),
                                _ => {
                                    let dx = a(0) + a(2) + a(4) + a(6) + a(8);
                                    let dy = a(1) + a(3) + a(5) + a(7) + a(9);
                                    let last = if dx.abs() > dy.abs() { (a(10), -dy) } else { (-dx, a(10)) };
                                    (core::array::from_fn(a), [a(6), a(7), a(8), a(9), last.0, last.1])
                                }
                            };
                            self.curve(c1);
                            self.curve(c2);
                        }
                        _ => {}
                    }
                    self.st.clear();
                }
                _ => self.st.clear(),
            }
        }
        false
    }
}

pub struct Type1 {
    chars: BTreeMap<Vec<u8>, Vec<u8>>,
    subrs: Vec<Vec<u8>>,
    pub encoding: BTreeMap<u8, Vec<u8>>,
    matrix: [f32; 6],
}

fn decrypt(d: &[u8], mut r: u16, skip: usize) -> Vec<u8> {
    d.iter()
        .map(|&c| {
            let p = c ^ (r >> 8) as u8;
            r = (c as u16).wrapping_add(r).wrapping_mul(52845).wrapping_add(22719);
            p
        })
        .skip(skip)
        .collect()
}

fn find(h: &[u8], p: &[u8], from: usize) -> Option<usize> {
    h.get(from..)?.windows(p.len()).position(|w| w == p).map(|k| k + from)
}

impl Type1 {
    pub fn parse(d: &[u8]) -> Option<Type1> {
        // PFB: via le intestazioni dei pezzi.
        let joined;
        let d = if d.first() == Some(&0x80) {
            let (mut v, mut i) = (Vec::new(), 0);
            while d.get(i) == Some(&0x80) && d.get(i + 1).is_some_and(|&t| t != 3) {
                let n = d.get(i + 2..i + 6).map_or(0, |s| u32::from_le_bytes(s.try_into().unwrap_or([0; 4])) as usize);
                v.extend_from_slice(d.get(i + 6..(i + 6 + n).min(d.len()))?);
                i += 6 + n;
            }
            joined = v;
            &joined[..]
        } else {
            d
        };
        let e = find(d, b"eexec", 0)?;
        let clear = &d[..e];
        let mut s = e + 5;
        while d.get(s).is_some_and(|&c| matches!(c, 9 | 10 | 13 | 32)) {
            s += 1;
        }
        let private = decrypt(&d[s..], 55665, 4);
        let mut encoding = BTreeMap::new();
        let mut matrix = [0.001, 0.0, 0.0, 0.001, 0.0, 0.0];
        if let Some(k) = find(clear, b"/FontMatrix", 0) {
            let mut l = Lex::new(&clear[k + 11..]);
            l.skip();
            if let Some(Obj::Arr(a)) = l.obj() {
                matrix = core::array::from_fn(|i| a.get(i).map_or(0.0, |o| o.num() as f32));
            }
        }
        if let Some(k) = find(clear, b"/Encoding", 0) {
            let mut l = Lex { d: clear, i: k + 9 };
            let mut last: (Option<f64>, Option<Obj>) = (None, None);
            while let Some(o) = l.obj() {
                match o {
                    Obj::Num(n) => last = (Some(n), None),
                    Obj::Name(_) => last.1 = Some(o),
                    Obj::Op(w) if w.as_slice() == b"put" => {
                        if let (Some(c), Some(n)) = &last {
                            encoding.insert(*c as u8, n.name().to_vec());
                        }
                    }
                    Obj::Op(w) if w.as_slice() == b"def" || w.as_slice() == b"readonly" => break,
                    Obj::Op(w) if w.as_slice() == b"StandardEncoding" => break,
                    _ => {}
                }
            }
        }
        let len_iv = find(&private, b"/lenIV", 0).and_then(|k| Lex::new(&private[k + 6..]).obj()).map_or(4, |o| o.int().max(0) as usize);
        // «… lunghezza RD byte»: il blocco binario dopo la parola che segue la lunghezza.
        let binary = |l: &mut Lex, n: f64| {
            l.obj();
            let a = l.i + 1;
            let b = a.saturating_add(n as usize).min(l.d.len());
            l.i = b;
            decrypt(&l.d[a.min(b)..b], 4330, len_iv)
        };
        let mut subrs: Vec<Vec<u8>> = Vec::new();
        if let Some(k) = find(&private, b"/Subrs", 0) {
            let mut l = Lex { d: &private, i: k + 6 };
            let count = l.obj().map_or(0, |o| o.int().clamp(0, 10_000)) as usize;
            subrs.resize(count, Vec::new());
            while let Some(o) = l.obj() {
                match o {
                    Obj::Op(w) if w.as_slice() == b"dup" => {
                        let (i, n) = (l.obj()?.int() as usize, l.obj()?.num());
                        let v = binary(&mut l, n);
                        if i < subrs.len() {
                            subrs[i] = v;
                        }
                    }
                    Obj::Name(_) => break,
                    Obj::Op(w) if w.as_slice() == b"ND" || w.as_slice() == b"|-" || w.as_slice() == b"def" => break,
                    _ => {}
                }
            }
        }
        let mut chars = BTreeMap::new();
        let k = find(&private, b"/CharStrings", 0)?;
        let mut l = Lex { d: &private, i: k + 12 };
        while let Some(o) = l.obj() {
            match o {
                Obj::Name(name) => {
                    if let Some(Obj::Num(n)) = l.obj() {
                        chars.insert(name.to_vec(), binary(&mut l, n));
                    }
                }
                Obj::Op(w) if w.as_slice() == b"end" => break,
                _ => {}
            }
        }
        Some(Type1 { chars, subrs, encoding, matrix })
    }

    pub fn outline(&self, name: &[u8], out: &mut Vec<Seg>) {
        let subrs: Vec<&[u8]> = self.subrs.iter().map(Vec::as_slice).collect();
        if let Some(c) = self.chars.get(name) {
            Pen::new(self.matrix, out, false, &subrs, &[]).run(c, 0);
        }
    }
}
