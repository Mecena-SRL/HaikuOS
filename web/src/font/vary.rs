//! Caratteri variabili: assi (`fvar`, `avar`), spostamenti dei punti (`gvar`) e variazioni dei
//! numeri (`HVAR`, `GDEF`, `CFF2`).

use super::open::B;
use crate::svg::path::P;
use alloc::vec::Vec;

#[derive(Debug, Clone, PartialEq)]
pub struct Axis {
    pub tag: [u8; 4],
    pub min: f32,
    pub def: f32,
    pub max: f32,
}

pub(super) fn axes(t: B) -> Option<Vec<Axis>> {
    let (at, n, size) = (t.u16(4)? as usize, t.u16(8)? as usize, t.u16(10)? as usize);
    (0..n.min(64)).map(|i| {
        let a = t.from(at + i * size)?;
        let v = |o| Some(a.u32(o)? as i32 as f32 / 65536.0);
        Some(Axis { tag: a.0.get(..4)?.try_into().ok()?, min: v(4)?, def: v(8)?, max: v(12)? })
    }).collect()
}

/// Posizione normalizzata (da -1 a 1, in 1/16384) dei valori chiesti; vuota = quella di partenza.
pub(super) fn place(axes: &[Axis], avar: B, want: impl Fn(&[u8; 4]) -> Option<f32>) -> Vec<i16> {
    let mut map = 8;
    let out: Vec<i16> = axes.iter().map(|a| {
        let v = want(&a.tag).unwrap_or(a.def).max(a.min).min(a.max);
        let n = if v < a.def { (v - a.def) / (a.def - a.min) } else if v > a.def { (v - a.def) / (a.max - a.def) } else { 0.0 };
        let n = crate::math::floor(n * 16384.0 + 0.5) as i32;
        let k = avar.u16(map).unwrap_or(0) as usize;
        let bent = bend(avar, map + 2, k, n).unwrap_or(n);
        map += 2 + 4 * k;
        bent.clamp(-16384, 16384) as i16
    }).collect();
    if out.iter().all(|v| *v == 0) { Vec::new() } else { out }
}

/// Curva di un asse (`avar`): coppie (da, a) in ordine, in mezzo si interpola.
fn bend(t: B, at: usize, n: usize, v: i32) -> Option<i32> {
    let pair = |i: usize| Some((t.i16(at + 4 * i)? as i32, t.i16(at + 4 * i + 2)? as i32));
    for i in 1..n {
        let ((a, x), (b, y)) = (pair(i - 1)?, pair(i)?);
        if v <= b && b > a {
            return Some(x + (v - a) * (y - x) / (b - a));
        }
    }
    None
}

/// Quanto pesa una regione in `c`: 1 sul culmine, 0 fuori.
fn weight(c: i16, lo: i16, peak: i16, hi: i16) -> f32 {
    let (c, a, p, b) = (c as f32, lo as f32, peak as f32, hi as f32);
    if peak == 0 || c == p || a > p || p > b || (a < 0.0 && b > 0.0) {
        1.0
    } else if c <= a || c >= b {
        0.0
    } else if c < p {
        (c - a) / (p - a)
    } else {
        (b - c) / (b - p)
    }
}

/// Numeri di punto compressi; `None` interno = tutti.
#[allow(clippy::type_complexity)]
fn numbers(d: B, at: &mut usize) -> Option<Option<Vec<u16>>> {
    let mut byte = || {
        *at += 1;
        d.u8(*at - 1)
    };
    let n = match byte()? as usize {
        0 => return Some(None),
        n if n & 0x80 != 0 => (n & 0x7f) << 8 | byte()? as usize,
        n => n,
    };
    let (mut out, mut v) = (Vec::with_capacity(n), 0u16);
    while out.len() < n {
        let c = byte()?;
        for _ in 0..(c & 0x7f) as usize + 1 {
            let step = if c & 0x80 != 0 { (byte()? as u16) << 8 | byte()? as u16 } else { byte()? as u16 };
            v = v.wrapping_add(step);
            out.push(v);
        }
    }
    Some(Some(out))
}

/// `n` spostamenti compressi.
fn steps(d: B, at: &mut usize, n: usize) -> Option<Vec<f32>> {
    let mut out = Vec::with_capacity(n);
    while out.len() < n {
        let c = d.u8(*at)?;
        *at += 1;
        for _ in 0..(c & 0x3f) + 1 {
            out.push(match c & 0xc0 {
                0x80 | 0xc0 => 0.0,
                0x40 => {
                    *at += 2;
                    d.i16(*at - 2)? as f32
                }
                _ => {
                    *at += 1;
                    d.u8(*at - 1)? as i8 as f32
                }
            });
        }
    }
    Some(out)
}

/// Spostamento di ogni punto di un glifo (`gvar`), compresi i quattro finti in coda. `ends`: ultimo
/// punto di ogni contorno; dove i punti toccati sono solo alcuni, gli altri li seguono.
pub(super) fn deltas(t: B, gid: u16, at: &[i16], pts: &[P], ends: &[usize]) -> Option<Vec<P>> {
    let (axes, shared) = (t.u16(4)? as usize, t.u32(8)? as usize);
    if axes != at.len() || gid >= t.u16(12)? {
        return None;
    }
    let long = t.u16(14)? & 1 != 0;
    let edge = |i: usize| if long { t.u32(20 + 4 * i).map(|v| v as usize) } else { t.u16(20 + 2 * i).map(|v| v as usize * 2) };
    let (a, b, base) = (edge(gid as usize)?, edge(gid as usize + 1)?, t.u32(16)? as usize);
    let d = B(t.0.get(base + a..base + b).filter(|d| !d.is_empty())?);
    let count = d.u16(0)?;
    let (mut head, mut body) = (4, d.u16(2)? as usize);
    let common = if count & 0x8000 != 0 { numbers(d, &mut body)? } else { None };
    let mut sum = alloc::vec![(0.0, 0.0); pts.len()];
    for _ in 0..count & 0xfff {
        let (size, ix) = (d.u16(head)? as usize, d.u16(head + 2)?);
        head += 4;
        let mut own = |bit: u16, n: usize| {
            let at = head;
            (ix & bit != 0).then(|| {
                head += 2 * n;
                at
            })
        };
        let peak = own(0x8000, axes).map_or((t, shared + (ix & 0xfff) as usize * 2 * axes), |o| (d, o));
        let mid = own(0x4000, 2 * axes);
        let mut k = 1.0;
        for (i, &c) in at.iter().enumerate() {
            let p = peak.0.i16(peak.1 + 2 * i)?;
            let (lo, hi) = match mid {
                Some(m) => (d.i16(m + 2 * i)?, d.i16(m + 2 * (axes + i))?),
                None => (p.min(0), p.max(0)),
            };
            k *= weight(c, lo, p, hi);
        }
        let mut o = body;
        body += size;
        if k == 0.0 {
            continue;
        }
        let list = if ix & 0x2000 != 0 { numbers(d, &mut o)? } else { common.clone() };
        let n = list.as_ref().map_or(pts.len(), Vec::len);
        let (xs, ys) = (steps(d, &mut o, n)?, steps(d, &mut o, n)?);
        let moves = xs.iter().zip(&ys).map(|(x, y)| (x * k, y * k));
        match list {
            None => sum.iter_mut().zip(moves).for_each(|(s, m)| *s = (s.0 + m.0, s.1 + m.1)),
            Some(l) => {
                let mut cur = alloc::vec![None; pts.len()];
                for (i, m) in l.iter().zip(moves) {
                    if let Some(c) = cur.get_mut(*i as usize) {
                        *c = Some(m);
                    }
                }
                follow(&mut cur, pts, ends);
                for (s, m) in sum.iter_mut().zip(cur) {
                    let m = m.unwrap_or_default();
                    *s = (s.0 + m.0, s.1 + m.1);
                }
            }
        }
    }
    Some(sum)
}

/// I punti non toccati di un contorno stanno fra i due toccati più vicini (IUP).
fn follow(d: &mut [Option<P>], pts: &[P], ends: &[usize]) {
    let mut s = 0;
    for &e in ends {
        let hit: Vec<usize> = (s..=e).filter(|&i| d[i].is_some()).collect();
        for (j, &a) in hit.iter().enumerate() {
            let b = hit[(j + 1) % hit.len()];
            let (da, db) = (d[a].unwrap_or_default(), d[b].unwrap_or_default());
            let mut i = a;
            loop {
                i = if i == e { s } else { i + 1 };
                if i == b || i == a {
                    break;
                }
                d[i] = Some((between(pts[i].0, (pts[a].0, da.0), (pts[b].0, db.0)), between(pts[i].1, (pts[a].1, da.1), (pts[b].1, db.1))));
            }
        }
        s = e + 1;
    }
}

fn between(v: f32, a: P, b: P) -> f32 {
    let (a, b) = if a.0 <= b.0 { (a, b) } else { (b, a) };
    if a.0 == b.0 {
        if a.1 == b.1 { a.1 } else { 0.0 }
    } else if v <= a.0 {
        a.1
    } else if v >= b.0 {
        b.1
    } else {
        a.1 + (v - a.0) * (b.1 - a.1) / (b.0 - a.0)
    }
}

/// Peso di ogni regione di un gruppo di variazioni (`ItemVariationData` numero `outer`).
pub(super) fn weights(store: B, outer: usize, at: &[i16]) -> Option<Vec<f32>> {
    let (regions, data) = (store.sub32(2)?, group(store, outer)?);
    let axes = (regions.u16(0)? as usize).min(at.len());
    (0..data.u16(4)? as usize).map(|i| {
        let r = data.u16(6 + 2 * i)? as usize * regions.u16(0)? as usize;
        (0..axes).try_fold(1.0, |k, a| {
            let v = |j: usize| regions.i16(4 + 6 * (r + a) + 2 * j);
            Some(k * weight(at[a], v(0)?, v(1)?, v(2)?))
        })
    }).collect()
}

/// Quante regioni ha un gruppo.
pub(super) fn regions(store: B, outer: usize) -> Option<usize> {
    group(store, outer)?.u16(4).map(|n| n as usize)
}

fn group(store: B, outer: usize) -> Option<B> {
    if outer >= store.u16(6)? as usize {
        return None;
    }
    store.sub32(8 + 4 * outer)
}

/// Variazione di un numero: riga `inner` del gruppo `outer`.
pub(super) fn item(store: B, outer: usize, inner: usize, at: &[i16]) -> Option<f32> {
    let data = group(store, outer)?;
    let (words, n) = (data.u16(2)?, data.u16(4)? as usize);
    let (long, wide) = (words & 0x8000 != 0, (words & 0x7fff) as usize);
    if inner >= data.u16(0)? as usize || wide > n {
        return None;
    }
    let (big, small) = if long { (4, 2) } else { (2, 1) };
    let mut o = 6 + 2 * n + inner * (wide * big + (n - wide) * small);
    let mut sum = 0.0;
    for (i, k) in weights(store, outer, at)?.into_iter().enumerate() {
        let size = if i < wide { big } else { small };
        sum += k * match size {
            4 => data.u32(o)? as i32 as f32,
            2 => data.i16(o)? as f32,
            _ => data.u8(o)? as i8 as f32,
        };
        o += size;
    }
    Some(sum)
}

/// Variazione dell'avanzamento di un glifo (`HVAR`).
pub(super) fn advance(t: B, gid: u16, at: &[i16]) -> Option<f32> {
    let store = t.sub32(4)?;
    let Some(m) = t.sub32(8) else { return item(store, 0, gid as usize, at) };
    let (f, wide) = (m.u8(1)? as usize, m.u8(0)? != 0);
    let (n, from) = if wide { (m.u32(2)? as usize, 6) } else { (m.u16(2)? as usize, 4) };
    let (size, bits) = ((f >> 4 & 3) + 1, (f & 15) + 1);
    let o = from + (gid as usize).min(n.max(1) - 1) * size;
    let v = (0..size).try_fold(0usize, |v, i| Some(v << 8 | m.u8(o + i)? as usize))?;
    item(store, v >> bits, v & ((1 << bits) - 1), at)
}
