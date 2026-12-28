//! PNG e APNG: tutti i tipi colore e profondità (1..16 bit), Adam7, palette, tRNS.
//! La codifica sceglie da sé grigi/palette/RGB(A) e il filtro per riga.
use super::reel::{Film, Head, Step, Then};
use super::{argb, u32be, zlib, Frame, Room, Shrink};
use crate::{Error, Image, Result};
use alloc::{borrow::Cow, vec, vec::Vec};
use core::ops::Range;

const SIG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

struct Hdr {
    w: u32,
    h: u32,
    depth: u8,
    ctype: u8,
    interlace: bool,
    pal: Vec<u32>,
    /// Colore trasparente (grigi/RGB) a 16 bit per canale.
    key: Option<[u16; 3]>,
}

/// Fotogramma APNG: controllo (fcTL) e dove stanno, nel file, i suoi dati compressi.
struct Fc {
    w: u32,
    h: u32,
    x: u32,
    y: u32,
    delay_ms: u32,
    then: Then,
    blend: bool,
    data: Vec<Range<usize>>,
}

pub(crate) struct Png {
    h: Hdr,
    /// Dove sta, nel file, l'immagine principale.
    idat: Vec<Range<usize>>,
    /// Fotogrammi APNG; `default_in_anim` se l'IDAT è anche il primo fotogramma.
    frames: Vec<Fc>,
    default_in_anim: bool,
    turns: u32,
}

fn parse(b: &[u8]) -> Result<Png> {
    if b.get(..8) != Some(SIG) {
        return Err(Error::Format);
    }
    let mut p = 8;
    let mut hdr: Option<Hdr> = None;
    let (mut idat, mut frames) = (Vec::new(), Vec::<Fc>::new());
    let (mut turns, mut default_in_anim) = (None, false);
    loop {
        let len = u32be(b, p)? as usize;
        let ty = b.get(p + 4..p + 8).ok_or(Error::Eof)?;
        let d = b.get(p + 8..p + 8 + len).ok_or(Error::Eof)?;
        if u32be(b, p + 8 + len)? != zlib::crc32(0, &b[p + 4..p + 8 + len]) {
            return Err(Error::Corrupt);
        }
        let at = p + 8..p + 8 + len;
        p += 12 + len;
        match ty {
            b"IHDR" => {
                if d.len() < 13 {
                    return Err(Error::Corrupt);
                }
                let (w, h, depth, ctype) = (u32be(d, 0)?, u32be(d, 4)?, d[8], d[9]);
                let ok = match ctype {
                    0 => matches!(depth, 1 | 2 | 4 | 8 | 16),
                    3 => matches!(depth, 1 | 2 | 4 | 8),
                    2 | 4 | 6 => matches!(depth, 8 | 16),
                    _ => false,
                };
                if !ok || d[10] != 0 || d[11] != 0 || d[12] > 1 {
                    return Err(Error::Corrupt);
                }
                hdr = Some(Hdr { w, h, depth, ctype, interlace: d[12] == 1, pal: Vec::new(), key: None });
            }
            b"PLTE" => {
                let h = hdr.as_mut().ok_or(Error::Corrupt)?;
                h.pal = d.chunks_exact(3).map(|c| argb(255, c[0], c[1], c[2])).collect();
            }
            b"tRNS" => {
                let h = hdr.as_mut().ok_or(Error::Corrupt)?;
                let v = |i: usize| d.get(i..i + 2).map(|s| u16::from_be_bytes([s[0], s[1]]));
                match h.ctype {
                    3 => {
                        for (c, &a) in h.pal.iter_mut().zip(d) {
                            *c = *c & 0xFF_FFFF | (a as u32) << 24;
                        }
                    }
                    0 => h.key = v(0).map(|g| [g; 3]),
                    2 => h.key = (|| Some([v(0)?, v(2)?, v(4)?]))(),
                    _ => {}
                }
            }
            b"acTL" => turns = Some(u32be(d, 4)?),
            b"fcTL" if turns.is_some() => {
                if d.len() < 26 {
                    return Err(Error::Corrupt);
                }
                let (num, den) = (u16::from_be_bytes([d[20], d[21]]) as u32, u16::from_be_bytes([d[22], d[23]]) as u32);
                let den = if den == 0 { 100 } else { den };
                default_in_anim |= idat.is_empty();
                frames.push(Fc {
                    w: u32be(d, 4)?,
                    h: u32be(d, 8)?,
                    x: u32be(d, 12)?,
                    y: u32be(d, 16)?,
                    delay_ms: num * 1000 / den,
                    then: [Then::Stay, Then::Clear, Then::Back].get(d[24] as usize).copied().unwrap_or(Then::Stay),
                    blend: d[25] == 1,
                    data: Vec::new(),
                });
            }
            b"IDAT" => idat.push(at),
            b"fdAT" if turns.is_some() => {
                let f = frames.last_mut().ok_or(Error::Corrupt)?;
                f.data.push((at.start + 4).min(at.end)..at.end);
            }
            b"IEND" => break,
            _ if ty[0] & 0x20 == 0 => return Err(Error::Unsupported), // critico sconosciuto
            _ => {}
        }
    }
    let h = hdr.ok_or(Error::Corrupt)?;
    if h.ctype == 3 && h.pal.is_empty() || idat.is_empty() {
        return Err(Error::Corrupt);
    }
    Ok(Png { h, idat, frames, default_in_anim, turns: turns.unwrap_or(1) })
}

/// I pezzi `at` del file, uno dopo l'altro.
fn join<'a>(b: &'a [u8], at: &[Range<usize>]) -> Cow<'a, [u8]> {
    match at {
        [r] => Cow::Borrowed(&b[r.clone()]),
        _ => Cow::Owned(at.iter().flat_map(|r| &b[r.clone()]).copied().collect()),
    }
}

/// Decodifica la sola immagine principale.
pub(crate) fn decode(b: &[u8], room: Room) -> Result<Image> {
    let p = parse(b)?;
    let whole = if p.idat.len() > 1 { b.len() as u64 } else { 0 };
    let k = room.fit(p.h.w, p.h.h, |_, px| 4 * px + 40 * p.h.w as u64 + whole)?;
    pixels(&p.h, p.h.w, p.h.h, &join(b, &p.idat), k)
}

/// Un APNG, da guardare un fotogramma per volta.
pub(crate) fn open(b: &[u8]) -> Result<Head> {
    // lo dichiara prima dell'immagine: gli altri PNG non si leggono fino in fondo per saperlo
    let mut at = 8;
    while b.get(at + 4..at + 8).ok_or(Error::Eof)? != b"acTL" {
        if &b[at + 4..at + 8] == b"IDAT" {
            return Err(Error::Format);
        }
        at = at.saturating_add(12 + u32be(b, at)? as usize);
    }
    let p = parse(b)?;
    if p.frames.is_empty() {
        return Err(Error::Format);
    }
    Ok(Head { w: p.h.w, h: p.h.h, turns: p.turns, start: 0, still: p.frames.len() == 1, film: Film::Png(p) })
}

impl Png {
    /// Il fotogramma `i`, che passa al prossimo.
    pub fn step(&self, b: &[u8], i: &mut usize) -> Result<Option<Step>> {
        let Some(f) = self.frames.get(*i) else { return Ok(None) };
        let fits = |at: u32, len: u32, most: u32| len > 0 && at.checked_add(len).is_some_and(|e| e <= most);
        if !fits(f.x, f.w, self.h.w) || !fits(f.y, f.h, self.h.h) {
            return Err(Error::Corrupt);
        }
        let data = if *i == 0 && self.default_in_anim { &self.idat } else { &f.data };
        let img = pixels(&self.h, f.w, f.h, &join(b, data), 0)?;
        *i += 1;
        Ok(Some(Step { img, x: f.x, y: f.y, blend: f.blend, ms: f.delay_ms, then: f.then }))
    }
}

/// Composizione "source over" non premoltiplicata.
pub(crate) fn over(s: u32, d: u32) -> u32 {
    let sa = s >> 24;
    if sa == 255 || d >> 24 == 0 {
        return s;
    }
    if sa == 0 {
        return d;
    }
    let da = (d >> 24) * (255 - sa) / 255;
    let a = sa + da;
    let ch = |k: u32| (((s >> k) & 255) * sa + ((d >> k) & 255) * da) / a;
    a << 24 | ch(16) << 16 | ch(8) << 8 | ch(0)
}

/// Un'immagine w×h dimezzata `k` volte: ogni riga si defiltra e si converte in ARGB appena decompressa.
fn pixels(h: &Hdr, w: u32, hh: u32, z: &[u8], k: u32) -> Result<Image> {
    let bits = [1, 0, 3, 1, 2, 0, 4][h.ctype as usize] * h.depth as usize;
    // giri dell'Adam7: prima colonna e riga, e ogni quante
    const ADAM: [(usize, usize, usize, usize); 7] =
        [(0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4), (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2)];
    let passes: &[_] = if h.interlace { &ADAM } else { &[(0, 0, 1, 1)] };
    let mut rows = passes.iter().flat_map(|&(x0, y0, dx, dy)| {
        let n = (w as usize + dx - 1 - x0) / dx;
        (y0..if n > 0 { hh as usize } else { 0 }).step_by(dy).map(move |y| (x0, dx, n, y, y == y0))
    });
    let (mut now, mut cur, mut prev, mut line) = (rows.next(), Vec::new(), Vec::new(), Vec::new());
    let mut out = Shrink::new(w, hh, k);
    let end = zlib::decompress_to(z, usize::MAX, &mut |mut d| {
        while let Some((x0, dx, n, y, first)) = now {
            // il primo byte dice il filtro
            let len = (n * bits).div_ceil(8) + 1;
            let (a, b) = d.split_at(d.len().min(len - cur.len()));
            cur.extend_from_slice(a);
            if cur.len() < len {
                return Ok(());
            }
            d = b;
            if first {
                prev.clear();
                prev.resize(len, 0);
            }
            unfilter(&mut cur, &prev, bits.div_ceil(8))?;
            line.clear();
            argb_row(h, &cur[1..], n, &mut line);
            if h.interlace {
                line.iter().enumerate().for_each(|(i, &p)| out.dot(x0 + i * dx, y, p));
            } else {
                out.row(&line);
            }
            core::mem::swap(&mut prev, &mut cur);
            cur.clear();
            now = rows.next();
        }
        Err(Error::Corrupt) // le righe ci sono tutte: quel che resta non serve
    });
    match now {
        Some(_) => Err(end.err().unwrap_or(Error::Eof)),
        None => Ok(out.done()),
    }
}

/// Rimette a posto una riga (il primo byte è il filtro), data quella sopra.
fn unfilter(row: &mut [u8], above: &[u8], bpp: usize) -> Result<()> {
    let (ft, cur, up) = (row[0], &mut row[1..], &above[1..]);
    match bpp {
        1 => undo::<1>(ft, cur, up),
        2 => undo::<2>(ft, cur, up),
        3 => undo::<3>(ft, cur, up),
        4 => undo::<4>(ft, cur, up),
        6 => undo::<6>(ft, cur, up),
        _ => undo::<8>(ft, cur, up),
    }
}

fn undo<const B: usize>(ft: u8, cur: &mut [u8], up: &[u8]) -> Result<()> {
    match ft {
        0 => {}
        1 => add::<B>(cur, up, |a, _, _| a),
        2 => cur.iter_mut().zip(up).for_each(|(x, b)| *x = x.wrapping_add(*b)),
        3 => add::<B>(cur, up, |a, b, _| ((a as u16 + b as u16) / 2) as u8),
        4 => add::<B>(cur, up, paeth),
        _ => return Err(Error::Corrupt),
    }
    Ok(())
}

/// Somma a ogni byte la previsione, dai byte a sinistra, sopra e sopra a sinistra dello stesso canale.
#[inline(always)]
fn add<const B: usize>(cur: &mut [u8], up: &[u8], guess: impl Fn(u8, u8, u8) -> u8) {
    let (mut a, mut c) = ([0; B], [0; B]);
    for (x, b) in cur.chunks_exact_mut(B).zip(up.chunks_exact(B)) {
        for k in 0..B {
            x[k] = x[k].wrapping_add(guess(a[k], b[k], c[k]));
            (a[k], c[k]) = (x[k], b[k]);
        }
    }
}

#[inline]
fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let p = a as i16 + b as i16 - c as i16;
    let (pa, pb, pc) = ((p - a as i16).abs(), (p - b as i16).abs(), (p - c as i16).abs());
    if pa <= pb && pa <= pc { a } else if pb <= pc { b } else { c }
}

/// Gli `n` pixel di una riga defiltrata, in ARGB.
fn argb_row(h: &Hdr, row: &[u8], n: usize, out: &mut Vec<u32>) {
    match (h.ctype, h.depth, h.key) {
        (2, 8, None) => out.extend(row.chunks_exact(3).map(|c| argb(255, c[0], c[1], c[2]))),
        (6, 8, _) => out.extend(row.chunks_exact(4).map(|c| argb(c[3], c[0], c[1], c[2]))),
        _ => out.extend((0..n).map(|x| sample(h, row, x))),
    }
}

#[inline]
fn sample(h: &Hdr, row: &[u8], x: usize) -> u32 {
    let d = h.depth as usize;
    // campione `i` della riga a profondità d (16 bit restituiti interi)
    let s = |i: usize| -> u16 {
        match d {
            16 => u16::from_be_bytes([row[i * 2], row[i * 2 + 1]]),
            8 => row[i] as u16,
            _ => ((row[i * d / 8] >> (8 - d - (i * d) % 8)) & ((1 << d) - 1) as u8) as u16,
        }
    };
    let to8 = |v: u16| -> u8 {
        match d {
            16 => (v >> 8) as u8,
            8 => v as u8,
            _ => (v as u32 * 255 / ((1 << d) - 1)) as u8,
        }
    };
    match h.ctype {
        0 => {
            let g = s(x);
            let a = if h.key.is_some_and(|k| k[0] == g) { 0 } else { 255 };
            let g = to8(g);
            argb(a, g, g, g)
        }
        2 => {
            let (r, g, b) = (s(3 * x), s(3 * x + 1), s(3 * x + 2));
            let a = if h.key == Some([r, g, b]) { 0 } else { 255 };
            argb(a, to8(r), to8(g), to8(b))
        }
        3 => h.pal.get(s(x) as usize).copied().unwrap_or(0xFF00_0000),
        4 => {
            let g = to8(s(2 * x));
            argb(to8(s(2 * x + 1)), g, g, g)
        }
        _ => argb(to8(s(4 * x + 3)), to8(s(4 * x)), to8(s(4 * x + 1)), to8(s(4 * x + 2))),
    }
}

// ---------------------------------------------------------------- encode

fn chunk(out: &mut Vec<u8>, ty: &[u8; 4], d: &[u8]) {
    out.extend_from_slice(&(d.len() as u32).to_be_bytes());
    let s = out.len();
    out.extend_from_slice(ty);
    out.extend_from_slice(d);
    let c = zlib::crc32(0, &out[s..]);
    out.extend_from_slice(&c.to_be_bytes());
}

/// Colori distinti se sono al più `max` (ricerca con hash aperto, esce presto).
pub(crate) fn palette_of(px: &[u32], max: usize) -> Option<Vec<u32>> {
    const N: usize = 1024;
    let mut tab = [0u32; N];
    let mut used = [false; N];
    let mut pal = Vec::new();
    let mut last = None;
    for &p in px {
        if last == Some(p) {
            continue;
        }
        last = Some(p);
        let mut i = (p.wrapping_mul(0x9E37_79B1) >> 22) as usize;
        while used[i] && tab[i] != p {
            i = (i + 1) & (N - 1);
        }
        if !used[i] {
            if pal.len() == max {
                return None;
            }
            used[i] = true;
            tab[i] = p;
            pal.push(p);
        }
    }
    Some(pal)
}

/// Scelta del formato: (tipo colore, profondità, palette).
fn choose(img: &Image) -> (u8, u8, Vec<u32>) {
    let opaque = super::opaque(img);
    let gray = img.px.iter().all(|&p| (p >> 16) as u8 == (p >> 8) as u8 && (p >> 8) as u8 == p as u8);
    if gray {
        return (if opaque { 0 } else { 4 }, 8, Vec::new());
    }
    if let Some(mut pal) = palette_of(&img.px, 256) {
        pal.sort_by_key(|&c| c >> 24); // trasparenti in testa: tRNS più corto
        let d = match pal.len() { 0..=2 => 1, 3..=4 => 2, 5..=16 => 4, _ => 8 };
        return (3, d, pal);
    }
    (if opaque { 2 } else { 6 }, 8, Vec::new())
}

/// Righe grezze (senza byte di filtro) nel formato scelto.
fn raw_rows(img: &Image, ctype: u8, depth: u8, pal: &[u32]) -> (Vec<u8>, usize, usize) {
    let w = img.w as usize;
    let ch = [1, 0, 3, 1, 2, 0, 4][ctype as usize];
    let rl = (w * ch * depth as usize).div_ceil(8);
    let mut out = vec![0u8; rl * img.h as usize];
    // palette ordinata per colore: ricerca binaria invece di 256 confronti a pixel
    let mut look: Vec<(u32, u8)> = pal.iter().enumerate().map(|(i, &c)| (c, i as u8)).collect();
    look.sort_unstable();
    for (y, row) in img.px.chunks(w).enumerate() {
        let o = &mut out[y * rl..(y + 1) * rl];
        for (x, &p) in row.iter().enumerate() {
            let [b, g, r, a] = p.to_le_bytes();
            match ctype {
                0 => o[x] = r,
                4 => o[2 * x..2 * x + 2].copy_from_slice(&[r, a]),
                2 => o[3 * x..3 * x + 3].copy_from_slice(&[r, g, b]),
                6 => o[4 * x..4 * x + 4].copy_from_slice(&[r, g, b, a]),
                _ => {
                    let i = look.binary_search_by_key(&p, |e| e.0).map_or(0, |k| look[k].1);
                    let d = depth as usize;
                    o[x * d / 8] |= i << (8 - d - (x * d) % 8);
                }
            }
        }
    }
    (out, rl, (ch * depth as usize).div_ceil(8))
}

/// Filtra le righe: per palette e <8 bit nessun filtro, altrimenti il filtro con
/// la minima somma dei valori assoluti (euristica di libpng).
fn filter(raw: &[u8], rl: usize, bpp: usize, adaptive: bool) -> Vec<u8> {
    let h = raw.len() / rl.max(1);
    let mut out = Vec::with_capacity(raw.len() + h);
    let zero = vec![0u8; rl];
    let mut cand = vec![0u8; rl];
    let mut best = vec![0u8; rl];
    for y in 0..h {
        let cur = &raw[y * rl..(y + 1) * rl];
        let prev = if y > 0 { &raw[(y - 1) * rl..y * rl] } else { &zero[..] };
        if !adaptive {
            out.push(0);
            out.extend_from_slice(cur);
            continue;
        }
        let (mut bt, mut bs) = (0u8, u64::MAX);
        for ft in 0..5u8 {
            for i in 0..rl {
                let a = if i >= bpp { cur[i - bpp] } else { 0 };
                let c = if i >= bpp { prev[i - bpp] } else { 0 };
                let b = prev[i];
                cand[i] = cur[i].wrapping_sub(match ft {
                    0 => 0,
                    1 => a,
                    2 => b,
                    3 => ((a as u16 + b as u16) / 2) as u8,
                    _ => paeth(a, b, c),
                });
            }
            let s: u64 = cand.iter().map(|&v| (v as i8).unsigned_abs() as u64).sum();
            if s < bs {
                bs = s;
                bt = ft;
                best.copy_from_slice(&cand);
            }
        }
        out.push(bt);
        out.extend_from_slice(&best);
    }
    out
}

fn level(q: u8) -> u8 {
    1 + (q.min(100) as u32 * 8 / 100) as u8
}

fn ihdr(out: &mut Vec<u8>, w: u32, h: u32, depth: u8, ctype: u8) {
    let mut d = Vec::with_capacity(13);
    d.extend_from_slice(&w.to_be_bytes());
    d.extend_from_slice(&h.to_be_bytes());
    d.extend_from_slice(&[depth, ctype, 0, 0, 0]);
    chunk(out, b"IHDR", &d);
}

/// Codifica PNG. `quality` 0..100 = sforzo di compressione.
pub fn encode(img: &Image, quality: u8) -> Vec<u8> {
    let (ctype, depth, pal) = choose(img);
    let mut out = SIG.to_vec();
    ihdr(&mut out, img.w, img.h, depth, ctype);
    if ctype == 3 {
        let p: Vec<u8> = pal.iter().flat_map(|&c| [(c >> 16) as u8, (c >> 8) as u8, c as u8]).collect();
        chunk(&mut out, b"PLTE", &p);
        let t: Vec<u8> = pal.iter().map(|&c| (c >> 24) as u8).collect();
        let n = t.iter().rposition(|&a| a != 255).map_or(0, |i| i + 1);
        if n > 0 {
            chunk(&mut out, b"tRNS", &t[..n]);
        }
    }
    let (raw, rl, bpp) = raw_rows(img, ctype, depth, &pal);
    let f = filter(&raw, rl, bpp, ctype != 3);
    chunk(&mut out, b"IDAT", &zlib::compress(&f, level(quality), ctype != 3));
    chunk(&mut out, b"IEND", &[]);
    out
}

/// PNG di una schermata (opaca), con poca memoria: un solo buffer filtrato (3 byte a pixel), senza copie.
pub fn encode_schermo(w: u32, h: u32, px: &[u32]) -> Vec<u8> {
    let rl = w as usize * 3;
    let mut f = Vec::with_capacity((rl + 1) * h as usize);
    for (y, row) in px.chunks(w as usize).enumerate() {
        // Filtro «Up»: la differenza dalla riga sopra, quasi tutta zeri su uno schermo.
        f.push(if y > 0 { 2 } else { 0 });
        for (x, &p) in row.iter().enumerate() {
            let su = if y > 0 { px[(y - 1) * w as usize + x] } else { 0 };
            let ([b, g, r, _], [sb, sg, sr, _]) = (p.to_le_bytes(), su.to_le_bytes());
            f.extend_from_slice(&[r.wrapping_sub(sr), g.wrapping_sub(sg), b.wrapping_sub(sb)]);
        }
    }
    let mut out = SIG.to_vec();
    ihdr(&mut out, w, h, 8, 2);
    chunk(&mut out, b"IDAT", &zlib::compress(&f, level(50), true));
    chunk(&mut out, b"IEND", &[]);
    out
}

/// Codifica APNG: fotogrammi interi RGBA, tutti delle dimensioni del primo.
pub fn encode_frames(frames: &[Frame], quality: u8) -> Result<Vec<u8>> {
    let first = &frames.first().ok_or(Error::Corrupt)?.img;
    let (w, h) = (first.w, first.h);
    let mut out = SIG.to_vec();
    ihdr(&mut out, w, h, 8, 6);
    let mut ac = (frames.len() as u32).to_be_bytes().to_vec();
    ac.extend_from_slice(&0u32.to_be_bytes());
    chunk(&mut out, b"acTL", &ac);
    let mut seq = 0u32;
    for (i, f) in frames.iter().enumerate() {
        if (f.img.w, f.img.h) != (w, h) || f.img.px.len() != (w * h) as usize {
            return Err(Error::Corrupt);
        }
        let mut fc = Vec::with_capacity(26);
        for v in [seq, w, h, 0, 0] {
            fc.extend_from_slice(&v.to_be_bytes());
        }
        fc.extend_from_slice(&(f.delay_ms.min(65535) as u16).to_be_bytes());
        fc.extend_from_slice(&1000u16.to_be_bytes());
        fc.extend_from_slice(&[0, 0]);
        chunk(&mut out, b"fcTL", &fc);
        seq += 1;
        let (raw, rl, bpp) = raw_rows(&f.img, 6, 8, &[]);
        let z = zlib::compress(&filter(&raw, rl, bpp, true), level(quality), true);
        if i == 0 {
            chunk(&mut out, b"IDAT", &z);
        } else {
            let mut d = seq.to_be_bytes().to_vec();
            d.extend_from_slice(&z);
            chunk(&mut out, b"fdAT", &d);
            seq += 1;
        }
    }
    chunk(&mut out, b"IEND", &[]);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::{decode, decode_frames};
    use crate::image::testutil::{maxdiff, pattern};

    #[test]
    fn roundtrip_kinds() {
        let rgba = pattern(61, 17, true);
        let rgb = pattern(61, 17, false);
        let mut gray = rgb.clone();
        gray.px.iter_mut().for_each(|p| *p = *p & 0xFF00_0000 | ((*p & 0xFF) * 0x01_0101));
        let mut ga = gray.clone();
        ga.px.iter_mut().enumerate().for_each(|(i, p)| *p = *p & 0xFF_FFFF | ((i % 256) as u32) << 24);
        let mut pal = Image::new(13, 9);
        pal.px.iter_mut().enumerate().for_each(|(i, p)| *p = [0xFFFF_0000, 0x8000_FF00, 0, 0xFF12_3456, 0xFF00_00FF][i % 5]);
        let mut two = Image::new(9, 3);
        two.px[4] = 0xFFFF_FFFF;
        for (img, ct) in [(&rgba, 6), (&rgb, 2), (&gray, 0), (&ga, 4), (&pal, 3), (&two, 0)] {
            assert_eq!(choose(img).0, ct);
            for q in [0, 50, 100] {
                assert_eq!(&decode(&encode(img, q)).unwrap(), img);
            }
        }
    }

    #[test]
    fn apng_roundtrip() {
        let frames: Vec<Frame> = (0..3)
            .map(|k| {
                let mut img = pattern(20, 10, true);
                img.px[k * 7] = 0xFF00_FF00;
                Frame { img, delay_ms: 40 * (k as u32 + 1) }
            })
            .collect();
        let e = encode_frames(&frames, 60).unwrap();
        assert_eq!(decode_frames(&e).unwrap(), frames);
        assert_eq!(decode(&e).unwrap(), frames[0].img);
    }

    #[test]
    fn over_blend() {
        assert_eq!(over(0x8000_0000 | 0xFF_FFFF, 0xFF00_0000), 0xFF80_8080);
    }

    #[test]
    fn reference_files() {
        let all = [
            fixture!("png_rgba.png"),
            fixture!("png_rgba16_i.png"),
            fixture!("png_rgb16.png"),
            fixture!("png_rgb_i.png"),
            fixture!("png_pal.png"),
            fixture!("png_g1.png"),
            fixture!("png_g2.png"),
            fixture!("png_g4.png"),
            fixture!("png_g16_i.png"),
            fixture!("png_ga.png"),
            fixture!("png_rgb_trns.png"),
            fixture!("png_g_trns.png"),
        ];
        for (i, (f, want)) in all.iter().enumerate() {
            assert_eq!(maxdiff(&decode(f).unwrap(), &want[0].img), 0, "fixture {i}");
        }
        let (f, want) = fixture!("png_anim.png");
        assert_eq!(decode_frames(f).unwrap(), want);
    }

    #[test]
    fn rejects_garbage() {
        let (f, _) = fixture!("png_rgba.png");
        let mut b = f.to_vec();
        b[40] ^= 1;
        assert_eq!(decode(&b), Err(Error::Corrupt));
        assert!(decode(&f[..f.len() - 30]).is_err());
        assert_eq!(decode(b"\x89PNG"), Err(Error::Format));
    }
}
