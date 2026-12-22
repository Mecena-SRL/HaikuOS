//! Contorni PostScript: tabelle `CFF ` e `CFF2`, programmi dei glifi «Type 2».

use super::open::B;
use super::vary;
use crate::svg::path::{Seg, P};
use alloc::vec::Vec;

/// Elenco di blocchi: dove comincia, quanti sono, byte per scarto.
#[derive(Clone, Copy, Default, Debug)]
struct Index {
    at: usize,
    n: usize,
    size: usize,
    /// Primo byte dopo l'elenco.
    end: usize,
}

impl Index {
    fn read(t: B, at: usize, two: bool) -> Option<Index> {
        let (n, head) = if two { (t.u32(at)? as usize, 4) } else { (t.u16(at)? as usize, 2) };
        if n == 0 {
            return Some(Index { end: at + head, ..Index::default() });
        }
        let mut x = Index { at: at + head + 1, n, size: t.u8(at + head)? as usize, end: 0 };
        x.end = x.data() + x.edge(t, n)?;
        (1..=4).contains(&x.size).then_some(x)
    }

    /// Gli scarti contano dal byte prima dei dati.
    fn data(&self) -> usize {
        self.at + (self.n + 1) * self.size - 1
    }

    fn edge(&self, t: B, i: usize) -> Option<usize> {
        (0..self.size).try_fold(0, |v, k| Some(v << 8 | t.u8(self.at + i * self.size + k)? as usize))
    }

    fn get<'a>(&self, t: B<'a>, i: usize) -> Option<&'a [u8]> {
        if i >= self.n {
            return None;
        }
        t.0.get(self.data() + self.edge(t, i)?..self.data() + self.edge(t, i + 1)?)
    }

    /// Le procedure si chiamano con un numero spostato, che dipende da quante sono.
    fn call<'a>(&self, t: B<'a>, i: f32) -> Option<&'a [u8]> {
        let bias = if self.n < 1240 { 107 } else if self.n < 33900 { 1131 } else { 32768 };
        self.get(t, usize::try_from(i as i32 + bias).ok()?)
    }
}

/// Tabella aperta.
pub(super) struct Cff {
    glyphs: Index,
    global: Index,
    /// Procedure locali e gruppo di variazioni di ogni parte del carattere.
    parts: Vec<(Index, usize)>,
    select: Option<usize>,
    /// `CFF2`: dove stanno le variazioni; i programmi non hanno la larghezza.
    store: Option<usize>,
    two: bool,
}

/// Voci di un dizionario: operatore (12 x = 0x0c00 + x) e suoi numeri.
fn dict(d: &[u8]) -> Vec<(u16, Vec<f32>)> {
    let (mut out, mut nums, mut i) = (Vec::new(), Vec::new(), 0);
    let b = B(d);
    while let Some(c) = b.u8(i) {
        i += 1;
        match c {
            12 => {
                out.push((0x0c00 | b.u8(i).unwrap_or(0) as u16, core::mem::take(&mut nums)));
                i += 1;
            }
            0..=27 => out.push((c as u16, core::mem::take(&mut nums))),
            28 => {
                nums.push(b.i16(i).unwrap_or(0) as f32);
                i += 2;
            }
            29 => {
                nums.push(b.u32(i).unwrap_or(0) as i32 as f32);
                i += 4;
            }
            30 => {
                // Decimale a mezzi byte: qui non serve il valore, basta saltarlo.
                while b.u8(i).is_some_and(|v| v & 15 != 15 && v >> 4 != 15) {
                    i += 1;
                }
                i += 1;
                nums.push(0.0);
            }
            32..=246 => nums.push(c as f32 - 139.0),
            247..=254 => {
                nums.push(pair(c, b.u8(i).unwrap_or(0)));
                i += 1;
            }
            _ => {}
        }
    }
    out
}

/// Numero di due byte dei dizionari e dei programmi.
fn pair(c: u8, d: u8) -> f32 {
    let (c, d) = (c as i32, d as i32);
    (if c < 251 { (c - 247) * 256 + d + 108 } else { -(c - 251) * 256 - d - 108 }) as f32
}

impl Cff {
    pub fn open(one: B, two: B) -> Option<Cff> {
        let (t, v2) = if one.0.is_empty() { (two, true) } else { (one, false) };
        let head = t.u8(2)? as usize;
        let (top, global) = if v2 {
            let n = t.u16(3)? as usize;
            (t.0.get(head..head + n)?, Index::read(t, head + n, true)?)
        } else {
            let tops = Index::read(t, Index::read(t, head, false)?.end, false)?;
            (tops.get(t, 0)?, Index::read(t, Index::read(t, tops.end, false)?.end, false)?)
        };
        let top = dict(top);
        let at = |d: &[(u16, Vec<f32>)], op: u16| d.iter().find(|e| e.0 == op).and_then(|e| e.1.last()).map(|v| *v as usize);
        // Blocco privato: (lunghezza, inizio); dentro, dove sono le procedure locali.
        let private = |d: &[(u16, Vec<f32>)]| -> Option<(Index, usize)> {
            let p = &d.iter().find(|e| e.0 == 18)?.1;
            let (n, o) = (*p.first()? as usize, *p.get(1)? as usize);
            let own = dict(t.0.get(o..o + n)?);
            Some((at(&own, 19).and_then(|s| Index::read(t, o + s, v2)).unwrap_or_default(), at(&own, 22).unwrap_or(0)))
        };
        let parts = match at(&top, 0x0c24) {
            Some(o) => {
                let fonts = Index::read(t, o, v2)?;
                (0..fonts.n.min(256)).map(|i| fonts.get(t, i).and_then(|d| private(&dict(d))).unwrap_or_default()).collect()
            }
            None => alloc::vec![private(&top).unwrap_or_default()],
        };
        Some(Cff { glyphs: Index::read(t, at(&top, 17)?, v2)?, global, parts, select: at(&top, 0x0c25), store: at(&top, 24), two: v2 })
    }

    /// Parte del carattere a cui appartiene un glifo.
    fn part(&self, t: B, gid: u16) -> Option<usize> {
        let Some(s) = self.select else { return Some(0) };
        let s = t.from(s)?;
        match s.u8(0)? {
            0 => s.u8(1 + gid as usize).map(|v| v as usize),
            3 => {
                let n = s.u16(1)? as usize;
                let i = super::open::search(n, |i| Some(super::open::within(gid as u32, s.u16(3 + 3 * i)? as u32, (s.u16(6 + 3 * i)? as u32).max(1) - 1)))?;
                s.u8(5 + 3 * i).map(|v| v as usize)
            }
            _ => None,
        }
    }

    /// Aggiunge a `out` il contorno di un glifo, `k` per unità e y verso il basso.
    pub fn outline(&self, t: B, gid: u16, at: &[i16], k: f32, out: &mut Vec<Seg>) {
        let Some(code) = self.glyphs.get(t, gid as usize) else { return };
        let (local, group) = self.part(t, gid).and_then(|p| self.parts.get(p)).copied().unwrap_or_default();
        let mut m = Machine { t, cff: self, local, at, group, st: Vec::new(), out, k, p: (0.0, 0.0), stems: 0, open: false, wide: !self.two, left: 200_000 };
        let _ = m.run(code, 0);
        if m.open {
            m.out.push(Seg::Close);
        }
    }
}

/// Esecutore dei programmi dei glifi.
struct Machine<'a> {
    t: B<'a>,
    cff: &'a Cff,
    local: Index,
    at: &'a [i16],
    group: usize,
    st: Vec<f32>,
    out: &'a mut Vec<Seg>,
    k: f32,
    p: P,
    stems: usize,
    open: bool,
    /// Il primo operatore può avere davanti la larghezza.
    wide: bool,
    left: u32,
}

impl Machine<'_> {
    fn pt(&self) -> P {
        (self.p.0 * self.k, -self.p.1 * self.k)
    }

    fn step(&mut self, dx: f32, dy: f32) -> P {
        self.p = (self.p.0 + dx, self.p.1 + dy);
        self.pt()
    }

    fn go(&mut self, dx: f32, dy: f32) {
        if self.open {
            self.out.push(Seg::Close);
        }
        self.open = true;
        let p = self.step(dx, dy);
        self.out.push(Seg::Move(p));
    }

    fn line(&mut self, dx: f32, dy: f32) {
        let p = self.step(dx, dy);
        self.out.push(Seg::Line(p));
    }

    fn curve(&mut self, d: [f32; 6]) {
        let (a, b, c) = (self.step(d[0], d[1]), self.step(d[2], d[3]), self.step(d[4], d[5]));
        self.out.push(Seg::Cubic(a, b, c));
    }

    /// Toglie la larghezza se il primo operatore ha un numero in più di quelli che usa.
    fn width(&mut self, extra: bool) {
        if core::mem::take(&mut self.wide) && extra && !self.st.is_empty() {
            self.st.remove(0);
        }
    }

    /// `Some(true)` = glifo finito.
    fn run(&mut self, code: &[u8], depth: u8) -> Option<bool> {
        if depth > 10 {
            return None;
        }
        let (b, mut i) = (B(code), 0);
        while let Some(op) = b.u8(i) {
            i += 1;
            self.left = self.left.checked_sub(1)?;
            match op {
                28 => {
                    self.st.push(b.i16(i)? as f32);
                    i += 2;
                }
                32..=246 => self.st.push(op as f32 - 139.0),
                247..=254 => {
                    self.st.push(pair(op, b.u8(i)?));
                    i += 1;
                }
                255 => {
                    self.st.push(b.u32(i)? as i32 as f32 / 65536.0);
                    i += 4;
                }
                10 | 29 => {
                    let n = self.st.pop()?;
                    let code = if op == 10 { self.local } else { self.cff.global }.call(self.t, n)?;
                    if self.run(code, depth + 1)? {
                        return Some(true);
                    }
                }
                11 => return Some(false),
                16 => self.blend()?,
                15 => self.group = self.st.pop()? as usize,
                _ => {
                    // Tutti gli altri consumano la pila intera.
                    let n = self.st.len();
                    match op {
                        1 | 3 | 18 | 23 | 19 | 20 => self.width(n % 2 == 1),
                        21 => self.width(n > 2),
                        4 | 22 => self.width(n > 1),
                        14 => self.width(n == 1 || n == 5),
                        _ => {}
                    }
                    let st = core::mem::take(&mut self.st);
                    let n = st.len();
                    match op {
                        1 | 3 | 18 | 23 => self.stems += n / 2,
                        19 | 20 => {
                            self.stems += n / 2;
                            i += self.stems.div_ceil(8);
                        }
                        21 => self.go(*st.first()?, *st.get(1)?),
                        22 => self.go(*st.first()?, 0.0),
                        4 => self.go(0.0, *st.first()?),
                        14 => return Some(true),
                        _ if self.open => self.draw(op, b.u8(i), &st)?,
                        _ => return None,
                    }
                    if op == 12 {
                        i += 1;
                    }
                }
            }
            if self.st.len() > 600 {
                return None;
            }
        }
        Some(false)
    }

    fn draw(&mut self, op: u8, next: Option<u8>, s: &[f32]) -> Option<()> {
        let n = s.len();
        let six = |s: &[f32]| -> Option<[f32; 6]> { s.get(..6)?.try_into().ok() };
        match op {
            // Linee, da sole o seguite da una curva; curve, da sole o seguite da una linea.
            5 | 25 => {
                let end = if op == 25 { n.checked_sub(6)? } else { n };
                s[..end].chunks_exact(2).for_each(|c| self.line(c[0], c[1]));
                if op == 25 {
                    self.curve(six(&s[end..])?);
                }
            }
            8 | 24 => {
                let mut c = s.chunks_exact(6);
                for c in &mut c {
                    self.curve(six(c)?);
                }
                if let (24, [x, y, ..]) = (op, c.remainder()) {
                    self.line(*x, *y);
                }
            }
            6 | 7 => {
                for (i, &v) in s.iter().enumerate() {
                    if (i % 2 == 0) == (op == 6) { self.line(v, 0.0) } else { self.line(0.0, v) }
                }
            }
            // Curve che partono e arrivano verticali (26) o orizzontali (27).
            26 | 27 => {
                let odd = n % 4 == 1;
                let mut side = if odd { s[0] } else { 0.0 };
                for c in s[odd as usize..].chunks_exact(4) {
                    let d = core::mem::take(&mut side);
                    self.curve(if op == 26 { [d, c[0], c[1], c[2], 0.0, c[3]] } else { [c[0], d, c[1], c[2], c[3], 0.0] });
                }
            }
            // Curve che alternano partenza verticale e orizzontale.
            30 | 31 => {
                let m = n / 4;
                for (i, c) in s.chunks_exact(4).enumerate() {
                    let last = if i + 1 == m && n % 4 == 1 { s[n - 1] } else { 0.0 };
                    self.curve(if (i % 2 == 0) == (op == 31) { [c[0], 0.0, c[1], c[2], last, c[3]] } else { [0.0, c[0], c[1], c[2], c[3], last] });
                }
            }
            12 => {
                let g = |i: usize| s.get(i).copied().unwrap_or(0.0);
                match next? {
                    34 => {
                        self.curve([g(0), 0.0, g(1), g(2), g(3), 0.0]);
                        self.curve([g(4), 0.0, g(5), -g(2), g(6), 0.0]);
                    }
                    35 => {
                        self.curve(six(s)?);
                        self.curve(six(&s[6..])?);
                    }
                    36 => {
                        self.curve([g(0), g(1), g(2), g(3), g(4), 0.0]);
                        self.curve([g(5), 0.0, g(6), g(7), g(8), -(g(1) + g(3) + g(7))]);
                    }
                    37 => {
                        let (x, y) = (g(0) + g(2) + g(4) + g(6) + g(8), g(1) + g(3) + g(5) + g(7) + g(9));
                        self.curve(six(s)?);
                        let (a, b) = if x.abs() > y.abs() { (g(10), -y) } else { (-x, g(10)) };
                        self.curve([g(6), g(7), g(8), g(9), a, b]);
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        Some(())
    }

    /// `blend` di CFF2: `n` valori, ognuno con le sue variazioni per regione.
    fn blend(&mut self) -> Option<()> {
        let n = self.st.pop()? as usize;
        let store = self.t.from(self.cff.store? + 2)?;
        let k = if self.at.is_empty() { Vec::new() } else { vary::weights(store, self.group, self.at)? };
        let regions = if self.at.is_empty() { vary::regions(store, self.group)? } else { k.len() };
        let from = self.st.len().checked_sub(n.checked_mul(regions + 1)?)?;
        for i in 0..n {
            let d: f32 = k.iter().enumerate().map(|(r, k)| k * self.st[from + n + i * regions + r]).sum();
            self.st[from + i] += d;
        }
        self.st.truncate(from + n);
        Some(())
    }
}
