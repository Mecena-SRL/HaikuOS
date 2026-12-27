//! `Assets.car`: il file dove un'app del Mac tiene insieme immagini e colori. È un archivio `BOMStore` (alberi di nomi e pezzi) con dentro pezzi
//! `CSI`. Scritto da noi dalle descrizioni pubbliche: gli studi di Timac e la libreria `carfile-go` di devcxm (MIT), per il formato `dmp2`.
use crate::objc::*;
use crate::paint::decode;
use crate::*;
use alloc::string::String;
use alloc::vec::Vec;

#[path = "../../../scarta/src/mac/lzfse.rs"]
mod lzfse;

fn b16(b: &[u8], at: usize) -> Option<usize> { b.get(at..at.checked_add(2)?).map(|x| u16::from_be_bytes([x[0], x[1]]) as usize) }
fn b32(b: &[u8], at: usize) -> Option<usize> { b.get(at..at.checked_add(4)?).map(|x| u32::from_be_bytes([x[0], x[1], x[2], x[3]]) as usize) }
fn l16(b: &[u8], at: usize) -> Option<usize> { b.get(at..at.checked_add(2)?).map(|x| u16::from_le_bytes([x[0], x[1]]) as usize) }
fn l32(b: &[u8], at: usize) -> Option<usize> { b.get(at..at.checked_add(4)?).map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]) as usize) }
fn l64(b: &[u8], at: usize) -> Option<u64> { Some(l32(b, at)? as u64 | (l32(b, at + 4)? as u64) << 32) }

/// `kinds`: che cosa dice ogni numero di una chiave; `names`: nome e numero di ogni cosa; `parts`: chiave, e dov'è il pezzo.
struct Car { all: Vec<u8>, kinds: Vec<usize>, names: Vec<(String, usize)>, parts: Vec<(Vec<usize>, usize, usize)> }
type Span = (usize, usize);
/// Le foglie di un albero: chiave e valore.
fn leaves(b: &[u8], span: &dyn Fn(usize) -> Option<Span>, root: usize) -> Option<Vec<(Span, Span)>> {
    let (t, n) = span(root)?;
    if n < 21 || b.get(t..t + 4)? != b"tree" { return None; }
    let mut at = span(b32(b, t + 8)?)?.0;
    for _ in 0..32 { if b16(b, at)? == 1 { break; } at = span(b32(b, at + 12)?)?.0; }
    let mut v = Vec::new();
    loop {
        for k in 0..b16(b, at + 2)? { v.push((span(b32(b, at + 16 + 8 * k)?)?, span(b32(b, at + 12 + 8 * k)?)?)); }
        let next = b32(b, at + 4)?;
        if next == 0 || v.len() > 1 << 18 { return Some(v); }
        at = span(next)?.0;
    }
}
fn open(all: Vec<u8>) -> Option<Car> {
    let b = &all[..];
    if b.get(..8)? != b"BOMStore" { return None; }
    let (index, vars) = (b32(b, 16)?, b32(b, 24)?);
    let count = b32(b, index)?;
    let span = |i: usize| -> Option<Span> { if i >= count { return None; } let (a, n) = (b32(b, index + 4 + 8 * i)?, b32(b, index + 8 + 8 * i)?); (a.checked_add(n)? <= b.len()).then_some((a, n)) };
    let (mut p, mut found) = (vars + 4, [None; 3]);
    for _ in 0..b32(b, vars)? {
        let (i, n) = (b32(b, p)?, *b.get(p + 4)? as usize);
        let name = b.get(p + 5..p + 5 + n)?;
        if let Some(k) = [&b"KEYFORMAT"[..], b"FACETKEYS", b"RENDITIONS"].iter().position(|k| *k == name) { found[k] = Some(i); }
        p += 5 + n;
    }
    let k = span(found[0]?)?.0;
    let kinds: Vec<usize> = (0..l32(b, k + 8)?.min(64)).map(|i| l32(b, k + 12 + 4 * i)).collect::<Option<_>>()?;
    let mut names = Vec::new();
    for (n, v) in leaves(b, &span, found[1]?)? {
        // Il numero di una cosa è l'attributo 17.
        if let Some(id) = (0..l16(b, v.0 + 4)?).find_map(|i| (l16(b, v.0 + 6 + 4 * i)? == 17).then(|| l16(b, v.0 + 8 + 4 * i))?) { names.push((String::from_utf8_lossy(b.get(n.0..n.0 + n.1)?).trim_end_matches('\0').into(), id)); }
    }
    let mut parts = Vec::new();
    for (n, v) in leaves(b, &span, found[2]?)? { parts.push(((0..n.1 / 2).map(|i| l16(b, n.0 + 2 * i).unwrap_or(0)).collect(), v.0, v.1)); }
    Some(Car { all, kinds, names, parts })
}
/// Punti a 8 bit: quattro byte (blu, verde, rosso, opacità) o due (grigio, opacità).
fn dots(v: &[u8], each: usize) -> Vec<u32> { v.chunks_exact(each).map(|c| match each { 4 => u32::from_le_bytes([c[0], c[1], c[2], c[3]]), 2 => u32::from_le_bytes([c[0], c[0], c[0], c[1]]), 3 => u32::from_le_bytes([c[0], c[1], c[2], 255]), _ => u32::from_le_bytes([c[0], c[0], c[0], 255]) }).collect() }
/// Righe che possono avere qualche byte in più in fondo.
fn tight(v: &[u8], w: usize, h: usize, each: usize) -> Option<Vec<u8>> { let step = v.len().checked_div(h)?; if step < w * each { return None; } Some(v.chunks_exact(step).take(h).flat_map(|r| r[..w * each].iter().copied()).collect()) }
fn squeeze(b: &[u8], max: usize) -> Option<Vec<u8>> { if b.starts_with(b"bvx") { lzfse::lzfse(b, max) } else { let mut o = Vec::new(); lzfse::lzvn(b, max, &mut o)?; Some(o) } }
fn tag(b: &[u8], t: &[u8; 4]) -> bool { b.starts_with(t) }

/// Un pezzo `dmp2`: ogni punto è la differenza da quelli vicini, in luce e due tinte.
fn deep(b: &[u8], w: usize, h: usize) -> Option<Vec<u32>> {
    if !tag(b.get(16..)?, b"dmp2") { return None; }
    let (how, parts, wide, high) = (*b.get(20)?, match *b.get(23)? { k @ 1..=4 => k as usize, _ => return None }, l16(b, 24)?, l16(b, 26)?);
    if wide != w || high > h { return None; }
    let max = w * h * 8 + h + 64;
    if how == 1 { return Some(dots(b.get(28..28 + w * high * parts)?, parts)); }
    let first = l32(b, 28)?;
    if how == 4 {
        // Una tavolozza; le parti che non ci sono dentro stanno per conto loro, prima dei numeri dei colori.
        let (n, inside) = (first & 0xFFFF, first >> 16);
        let colors = b.get(32..32 + n * parts)?;
        let at = 32 + n * parts;
        let v = squeeze(b.get(at + 4..at + 4 + l32(b, at)?)?, max)?;
        let (all, apart) = (w * high, parts.checked_sub(inside)?);
        let mut o = Vec::with_capacity(all * parts);
        for i in 0..all { let c = *v.get(all * apart + i)? as usize * parts; o.extend(colors.get(c..c + inside)?); for k in 0..apart { o.push(v[k * all + i]); } }
        return Some(dots(&o, parts));
    }
    let (mut o, mut at, mut n) = (Vec::with_capacity(w * h), 32usize, first);
    loop {
        let v = squeeze(b.get(at..at.checked_add(n)?)?, max)?;
        if how == 3 { o.extend(dots(&v, parts)); } else if how == 2 { waves(&v, w, parts, &mut o)?; } else { return None; }
        at += n;
        if o.len() >= w * h || at + 4 > b.len() { return Some(o); }
        n = l32(b, at)?;
        at += 4;
    }
}
fn waves(v: &[u8], w: usize, parts: usize, o: &mut Vec<u32>) -> Option<()> {
    let (clear, tones) = (parts % 2 == 0, if parts > 2 { 3 } else { 1 });
    let row = clear as usize * w + 1 + 2 * tones * w;
    let h = v.len() / row;
    if h == 0 { return None; }
    let (a, rest) = v.split_at(if clear { w * h } else { 0 });
    let (hint, rest) = rest.split_at(h);
    let (hi, lo) = rest.split_at(tones * w * h);
    let (mut old, mut now) = (alloc::vec![[0i32; 3]; w], alloc::vec![[0i32; 3]; w]);
    for y in 0..h {
        for x in 0..w {
            for t in 0..tones {
                let i = (y * w + x) * tones + t;
                let n = (hi[i] as u16) << 8 | lo[i] as u16;
                let d = if n & 1 != 0 { -((n >> 1) as i32) } else { (n >> 1) as i32 };
                // Da chi si parte: nessuno, il più simile fra quello a sinistra e quello sopra, sinistra, sopra, la media.
                let (left, up) = (if x > 0 { now[x - 1][t] } else { 0 }, old[x][t]);
                let from = match hint[y] {
                    1 => if x == 0 { up } else { let c = old[x - 1][0]; if (old[x][0] - c).abs() > (now[x - 1][0] - c).abs() { up } else { left } },
                    2 => left,
                    3 => up,
                    4 => if x == 0 { up } else { let s = left + up + 1; if s < 0 { (s + 1) >> 1 } else { s >> 1 } },
                    _ => 0,
                };
                now[x][t] = (d + from) as i16 as i32;
            }
            let k = if clear { a[y * w + x] } else { 255 };
            let [l, p, q] = now[x];
            o.push(if tones == 1 { u32::from_le_bytes([l as u8, l as u8, l as u8, k]) } else {
                let m = l - q;
                let r = m - p;
                u32::from_le_bytes([(r + 2 * p) as u8, (m + 2 * q) as u8, r as u8, k])
            });
        }
        core::mem::swap(&mut old, &mut now);
    }
    Some(())
}
/// `palette-img`: colori, poi il numero del colore di ogni punto in pochi bit, a parole di 16.
fn few(v: &[u8], w: usize, h: usize) -> Option<Vec<u32>> {
    if l32(v, 0)? != 0xCAFE_F00D { return None; }
    let n = l16(v, 8)?;
    let c = v.get(10..10 + 4 * n)?;
    let k = (n.max(2) - 1).ilog2() + 1;
    let k = k.next_power_of_two() as usize;
    let step = (w * k).div_ceil(16) * 2;
    let mut o = Vec::with_capacity(w * h);
    for y in 0..h { for x in 0..w { let i = l16(v, 10 + 4 * n + y * step + x * k / 16 * 2)? >> (16 - k - x * k % 16) & ((1 << k) - 1); let e = c.get(4 * i..4 * i + 4)?; o.push(u32::from_be_bytes([e[0], e[1], e[2], e[3]])); } }
    Some(o)
}
/// I punti di un pezzo `CELM`.
fn cells(b: &[u8], w: usize, h: usize, each: usize) -> Option<Vec<u32>> {
    let (how, b) = (l32(b, 8)?, b.get(16..)?);
    let max = w.checked_mul(h)?.checked_mul(8)? + 4096;
    // A fette, una sopra l'altra.
    if tag(b, b"KCBC") {
        let (mut o, mut at) = (Vec::with_capacity(w * h), 0);
        while o.len() < w * h { let (rows, n) = (l32(b, at + 12)?, l32(b, at + 16)?); let p = b.get(at + 20..at + 20 + n)?; o.extend(match how { 11 => deep(p, w, rows)?, 4 | 3 => dots(&tight(&squeeze(p, max)?, w, rows, each)?, each), _ => return None }); at += 20 + n; }
        return Some(o);
    }
    match how { 0 => Some(dots(&tight(b, w, h, each)?, each)), 3 | 4 => Some(dots(&tight(&squeeze(b, max)?, w, h, each)?, each)), 8 => few(&squeeze(b, max)?, w, h), 11 => deep(b, w, h), _ => None }
}
impl Car {
    fn of(&self, key: &[usize], kind: usize) -> usize { self.kinds.iter().position(|k| *k == kind).and_then(|i| key.get(i)).copied().unwrap_or(0) }
    /// L'immagine di un pezzo, e quanti punti ha per ogni misura.
    unsafe fn draw(&self, at: usize, n: usize, deep: u8) -> Option<(Ref, f64)> {
        let b = self.all.get(at..at + n)?;
        let (w, h, scale) = (l32(b, 12)?, l32(b, 16)?, (l32(b, 20)?.max(100)) as f64 / 100.0);
        let (more, count) = (l32(b, 168)?, l32(b, 172)?);
        let (notes, data) = (b.get(180 + 4 * count..)?.get(..more)?, b.get(180 + 4 * count + more..)?);
        if tag(data, b"MLEC") {
            if w == 0 || h == 0 || w > 16384 || h > 16384 { return None; }
            let v = cells(data, w, h, match b.get(24..28)? { b"BGRA" => 4, b" 8AG" => 2, _ => return None })?;
            return (v.len() == w * h).then(|| (quartz::picture(w, h, v), scale));
        }
        if tag(data, b"DWAR") { let d = data.get(12..12 + l32(data, 8)?)?; return decode(d).map(|g| (g, scale)); }
        // Un pezzo che è un ritaglio di un altro: le icone piccole stanno tutte in un foglio.
        let mut p = 0;
        while deep == 0 && p + 8 <= notes.len() {
            let (k, n) = (l32(notes, p)?, l32(notes, p + 4)?);
            if k == 1010 {
                let c = notes.get(p + 8..)?;
                let [x, y, w, h] = [8, 12, 16, 20].map(|i| l32(c, i).unwrap_or(0));
                let want: Vec<(usize, usize)> = (0..l32(c, 26)? / 4).filter_map(|i| Some((l16(c, 30 + 4 * i)?, l16(c, 32 + 4 * i)?))).collect();
                let sheet = self.parts.iter().find(|s| want.iter().all(|&(k, v)| k == 0 || self.of(&s.0, k) == v))?;
                let (g, _) = self.draw(sheet.1, sheet.2, 1)?;
                let high = quartz::CGImageGetHeight(g);
                let r = quartz::CGImageCreateWithImageInRect(g, quartz::rect(x as f64, high.checked_sub(y + h)? as f64, w as f64, h as f64));
                objc_release(g);
                return (r != 0).then_some((r, scale));
            }
            p += 8 + n;
        }
        None
    }
}
unsafe fn car() -> Option<&'static Car> {
    static mut CAR: Option<Option<Car>> = None;
    let c = &mut *&raw mut CAR;
    if c.is_none() {
        let p = send!(folder::main_pack(), "pathForResource:ofType:", found::words("Assets"), found::words("car"));
        *c = Some(if p == 0 { None } else { folder::slurp(&cf::string(p)).ok().and_then(open) });
    }
    c.as_ref()?.as_ref()
}
/// L'immagine che il programma chiama `name`: la più definita, di giorno. Con quanti punti per misura, e se si colora da sé.
pub unsafe fn image(name: &str) -> Option<(Ref, f64, bool)> {
    let c = car()?;
    let id = c.names.iter().find(|n| n.0 == name)?.1;
    let mut v: Vec<_> = c.parts.iter().filter(|p| c.of(&p.0, 17) == id && c.of(&p.0, 7) == 0).collect();
    let size = |p: &&&(Vec<usize>, usize, usize)| l32(&c.all, p.1 + 12).unwrap_or(0);
    v.sort_by_key(|p| core::cmp::Reverse(size(&p)));
    v.into_iter().find_map(|p| { let (g, s) = c.draw(p.1, p.2, 0)?; Some((g, s, l32(&c.all, p.1 + 8)? & 1 << 10 != 0)) })
}
/// Il colore che il programma chiama `name`.
pub unsafe fn color(name: &str) -> Option<[f64; 4]> {
    let c = car()?;
    let id = c.names.iter().find(|n| n.0 == name)?.1;
    let p = c.parts.iter().find(|p| c.of(&p.0, 17) == id && c.of(&p.0, 7) == 0)?;
    let b = c.all.get(p.1..p.1 + p.2)?;
    let d = b.get(180 + 4 * l32(b, 172)? + l32(b, 168)?..)?;
    if !tag(d, b"RLOC") { return None; }
    let k = |i: usize| l64(d, 16 + 8 * i).map(f64::from_bits);
    if l32(d, 12)? == 2 { let g = k(0)?; Some([g, g, g, k(1)?]) } else { Some([k(0)?, k(1)?, k(2)?, k(3)?]) }
}
