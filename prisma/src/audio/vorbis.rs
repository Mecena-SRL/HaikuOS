//! Ogg Vorbis: lettore Ogg minimo (pagine, pacchetti, granule position) e decodificatore
//! Vorbis I completo: codebook (lookup 1 e 2), floor 0 e 1, residue 0/1/2, accoppiamento,
//! blocchi corti e lunghi, IMDCT via FFT. Inizio e fine tagliati dalla granule position
//! come fa libvorbis; canali nell'ordine WAV (come ffmpeg). Commenti come tag, con la
//! copertina METADATA_BLOCK_PICTURE.
use super::{Meta, Tags};
use crate::audio::mp3::{reserve, Tree, MAX_SAMPLES};
use crate::image::ops::m;
use crate::mem::Free;
use crate::{Error, Pcm, Result};
use alloc::{boxed::Box, string::String, vec, vec::Vec};
use core::f32::consts::{FRAC_PI_2, PI};

// ---------------------------------------------------------------- Ogg

/// Pagina Ogg: (serial, flag, granule, inizio del lacing, segmenti).
type Page = (u32, u8, i64, usize, usize);

/// Pacchetti di un flusso logico Ogg; tiene solo posizioni, i byte li passa chi chiama.
#[derive(Clone)]
pub(crate) struct Ogg {
    next: usize,
    serial: u32,
    /// Pagina corrente: inizio e lunghezza del lacing (i dati seguono).
    lace: (usize, usize),
    seg: usize,
    off: usize,
    granule: i64,
    pub(crate) eos: bool,
}

impl Ogg {
    /// Il flusso la cui pagina iniziale comincia con `magic`.
    pub(crate) fn new(b: &[u8], magic: &[u8]) -> Option<Ogg> {
        let mut o = Ogg { next: 0, serial: 0, lace: (0, 0), seg: 0, off: 0, granule: -1, eos: false };
        loop {
            let (serial, flags, _, l, n) = o.page(b)?;
            if flags & 2 != 0 && b.get(l + n..).is_some_and(|d| d.starts_with(magic)) {
                o.serial = serial;
                o.next = 0;
                return Some(o);
            }
        }
    }

    /// Pagina successiva di qualunque flusso.
    fn page(&mut self, b: &[u8]) -> Option<Page> {
        loop {
            let p = self.next;
            let h = b.get(p..p + 27)?;
            if !h.starts_with(b"OggS") || h[4] != 0 {
                // risincronizzazione
                self.next = p + 1 + b[p + 1..].windows(4).position(|w| w == b"OggS")?;
                continue;
            }
            let lace = b.get(p + 27..p + 27 + h[26] as usize)?;
            self.next = p + 27 + lace.len() + lace.iter().map(|&x| x as usize).sum::<usize>();
            let le = |i: usize| u32::from_le_bytes([h[i], h[i + 1], h[i + 2], h[i + 3]]);
            let g = (le(10) as i64) << 32 | le(6) as i64;
            return Some((le(14), h[5], g, p + 27, lace.len()));
        }
    }

    /// Prossimo pacchetto e, se è l'ultimo che si chiude nella sua pagina, la granule di questa.
    pub(crate) fn packet(&mut self, b: &[u8]) -> Option<(Vec<u8>, Option<i64>)> {
        let mut pk = Vec::new();
        loop {
            while self.seg == self.lace.1 {
                if self.eos {
                    return None;
                }
                let (serial, flags, g, l, n) = self.page(b)?;
                if serial != self.serial {
                    continue;
                }
                if flags & 1 == 0 {
                    pk.clear();
                }
                (self.lace, self.seg, self.off, self.granule, self.eos) = ((l, n), 0, l + n, g, flags & 4 != 0);
            }
            let lace = &b[self.lace.0..self.lace.0 + self.lace.1];
            let l = lace[self.seg] as usize;
            self.seg += 1;
            pk.extend_from_slice(b.get(self.off..self.off + l)?);
            self.off += l;
            if l < 255 {
                let last = lace[self.seg..].iter().all(|&x| x == 255);
                return Some((pk, last.then_some(self.granule)));
            }
        }
    }

    /// Granule dell'ultima pagina del flusso.
    fn last_granule(&self, b: &[u8]) -> i64 {
        let mut o = self.clone();
        let mut g = -1;
        while let Some((s, _, x, ..)) = o.page(b) {
            if s == self.serial && x >= 0 {
                g = x;
            }
        }
        g
    }
}

/// Commenti Vorbis (anche di Opus e FLAC) come tag; `p` comincia dalla lunghezza del vendor.
pub(crate) fn comments(p: &[u8], t: &mut Tags) {
    let at = |i: usize| p.get(i..i + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]) as usize);
    let Some(mut i) = at(0).map(|v| 4 + v) else { return };
    let Some(n) = at(i) else { return };
    i += 4;
    let mut kind = None;
    for _ in 0..n {
        let Some(c) = at(i).and_then(|l| p.get(i + 4..i + 4 + l)) else { break };
        i += 4 + c.len();
        let c = String::from_utf8_lossy(c);
        let Some((k, v)) = c.split_once('=') else { continue };
        match k.to_ascii_uppercase().as_str() {
            "TITLE" => t.title = v.into(),
            "ARTIST" => t.artist = v.into(),
            "ALBUM" => t.album = v.into(),
            "DATE" | "YEAR" => t.year = super::mp3::num(v),
            "TRACKNUMBER" => t.track = super::mp3::num(v),
            "DISCNUMBER" => t.disc = super::mp3::num(v),
            "GENRE" => t.genre = v.into(),
            "METADATA_BLOCK_PICTURE" => {
                if let Some((ty, img)) = picture(&base64(v)) {
                    if kind.is_none() || ty == 3 && kind != Some(3) {
                        (t.cover, kind) = (Some(img), Some(ty));
                    }
                }
            }
            "COVERART" if kind.is_none() => (t.cover, kind) = (Some(base64(v)), Some(0)),
            _ => {}
        }
    }
}

/// Blocco PICTURE di FLAC: (tipo, immagine).
pub(crate) fn picture(b: &[u8]) -> Option<(u32, Vec<u8>)> {
    let at = |i: usize| b.get(i..i + 4).map(|s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]) as usize);
    let mut i = 8 + at(4)?;
    i += 4 + at(i)? + 16;
    Some((at(0)? as u32, b.get(i + 4..i + 4 + at(i)?)?.to_vec()))
}

fn base64(s: &str) -> Vec<u8> {
    let (mut o, mut acc, mut n) = (Vec::new(), 0u32, 0);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => continue,
        };
        (acc, n) = (acc << 6 | v as u32, n + 6);
        if n >= 8 {
            n -= 8;
            o.push((acc >> n) as u8);
        }
    }
    o
}

// ---------------------------------------------------------------- bit e codebook

/// Lettore LSB-first; oltre la fine legge zeri e `eop` diventa vero.
struct Bits<'a> {
    b: &'a [u8],
    pos: usize,
}

impl Bits<'_> {
    fn get(&mut self, n: u32) -> u32 {
        let i = self.pos >> 3;
        let w = (0..5).fold(0u64, |w, k| w | (*self.b.get(i + k).unwrap_or(&0) as u64) << (8 * k));
        self.pos += n as usize;
        (w >> ((self.pos - n as usize) & 7) & ((1u64 << n) - 1)) as u32
    }
    fn eop(&self) -> bool {
        self.pos > self.b.len() * 8
    }
}

/// Bit che servono a scrivere `x` (0 per 0).
fn ilog(x: u32) -> u32 {
    32 - x.leading_zeros()
}

/// float32 di Vorbis: mantissa di 21 bit, esponente di 10 con bias 788.
fn float32(x: u32) -> f32 {
    let e = (x >> 21 & 0x3FF) as i32 - 788;
    let v = (x & 0x1F_FFFF) as f64 * f64::from_bits(((e.clamp(-1022, 1023) + 1023) as u64) << 52);
    (if x >> 31 != 0 { -v } else { v }) as f32
}

/// Tetto ai valori dei codebook (voci e vettori), contro le intestazioni ostili: libvorbis a 5.1 e qualità 10 ne ha 105.341.
const MAX_VALUES: usize = 1 << 18;

struct Book {
    dim: usize,
    /// `None`: una sola voce usata (sempre quella, un bit).
    tree: Option<Tree>,
    single: u32,
    /// Vettori VQ, `dim` valori per voce (vuoto senza lookup).
    vq: Vec<f32>,
}

impl Book {
    fn parse(bs: &mut Bits, budget: &mut usize, free: Free) -> Option<Book> {
        if bs.get(24) != 0x564342 {
            return None;
        }
        let (dim, entries) = (bs.get(16) as usize, bs.get(24) as usize);
        *budget = budget.checked_sub(entries.max(1))?;
        // per ogni voce il codice e due rami dell'albero, in elenchi che raddoppiano
        free.need(80 * entries).ok()?;
        let mut lens = vec![0u8; entries];
        if bs.get(1) == 1 {
            // lunghezze ordinate: gruppi di voci con la stessa lunghezza crescente
            let (mut e, mut l) = (0, bs.get(5) + 1);
            while e < entries {
                let n = bs.get(ilog((entries - e) as u32)) as usize;
                lens.get_mut(e..e + n)?.fill(l as u8);
                (e, l) = (e + n, l + 1);
                if l > 32 && e < entries || bs.eop() {
                    return None;
                }
            }
        } else {
            let sparse = bs.get(1) == 1;
            for l in &mut lens {
                if !sparse || bs.get(1) == 1 {
                    *l = bs.get(5) as u8 + 1;
                }
                if bs.eop() {
                    return None;
                }
            }
        }
        let used = lens.iter().filter(|&&l| l > 0).count();
        let mut b = Book { dim, tree: None, single: 0, vq: Vec::new() };
        if used == 1 {
            b.single = lens.iter().position(|&l| l > 0)? as u32;
        } else if used > 1 {
            b.tree = Some(Tree::new(codewords(&lens)?)?);
        }
        let kind = bs.get(4);
        if kind == 1 || kind == 2 {
            let (min, delta) = (float32(bs.get(32)), float32(bs.get(32)));
            let (bits, seq) = (bs.get(4) + 1, bs.get(1) == 1);
            let n = if kind == 1 { lookup1(entries, dim) } else { entries.checked_mul(dim)? };
            *budget = budget.checked_sub(n.max(entries.checked_mul(dim)?))?;
            free.need(8 * n.max(entries * dim)).ok()?;
            let mul: Vec<f32> = (0..n).map(|_| bs.get(bits) as f32).collect();
            if bs.eop() || n == 0 && dim > 0 {
                return None;
            }
            b.vq = Vec::with_capacity(entries * dim);
            for e in 0..entries {
                let (mut last, mut div) = (0.0, 1);
                for i in 0..dim {
                    let k = if kind == 1 { e / div % n } else { e * dim + i };
                    let v = mul[k] * delta + min + last;
                    b.vq.push(v);
                    if seq {
                        last = v;
                    }
                    div = div.saturating_mul(n);
                }
            }
        } else if kind != 0 {
            return None;
        }
        Some(b)
    }

    fn scalar(&self, bs: &mut Bits) -> Option<u32> {
        match &self.tree {
            Some(t) => t.decode(|| bs.get(1)),
            None => {
                bs.get(1);
                Some(self.single)
            }
        }
    }

    fn vector(&self, bs: &mut Bits) -> Option<&[f32]> {
        let e = self.scalar(bs)? as usize;
        self.vq.get(e * self.dim..(e + 1) * self.dim)
    }
}

/// Il più grande r con r^dim ≤ voci.
fn lookup1(entries: usize, dim: usize) -> usize {
    let fits = |r: usize| (0..dim).try_fold(1usize, |a, _| a.checked_mul(r)).is_some_and(|p| p <= entries);
    let (mut lo, mut hi) = (0, entries.max(1));
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if fits(mid) {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    lo
}

/// Codici di Huffman di Vorbis: a ogni voce il più basso codice libero della sua lunghezza.
fn codewords(lens: &[u8]) -> Option<Vec<(u32, u32, u32)>> {
    let mut avail = [0u64; 33];
    let mut out = Vec::new();
    for (k, &l) in lens.iter().enumerate().filter(|x| *x.1 > 0) {
        let l = l as usize;
        if out.is_empty() {
            (1..=l).for_each(|i| avail[i] = 1 << (32 - i));
            out.push((k as u32, 0, l as u32));
            continue;
        }
        let z = (1..=l).rev().find(|&z| avail[z] != 0)?;
        let r = core::mem::take(&mut avail[z]);
        out.push((k as u32, (r >> (32 - l)) as u32, l as u32));
        for (y, a) in avail.iter_mut().enumerate().take(l + 1).skip(z + 1) {
            *a = r + (1 << (32 - y));
        }
    }
    Some(out)
}

// ---------------------------------------------------------------- configurazione

struct Floor0 {
    order: usize,
    rate: u32,
    bark: u32,
    amp_bits: u32,
    amp_off: u32,
    books: Vec<usize>,
}

struct Floor1 {
    /// Classe di ogni partizione; per classe: dimensioni, bit delle sottoclassi, masterbook, libri.
    part: Vec<usize>,
    class: Vec<(usize, u32, usize, [i32; 8])>,
    mult: i32,
    xs: Vec<i32>,
    /// Indici per x crescente e vicini (basso, alto) di ogni punto.
    order: Vec<usize>,
    near: Vec<(usize, usize)>,
}

enum Floor {
    Zero(Floor0),
    One(Floor1),
}

struct Residue {
    kind: u16,
    begin: usize,
    end: usize,
    psize: usize,
    classes: usize,
    classbook: usize,
    books: Vec<[i32; 8]>,
}

struct Mapping {
    mux: Vec<usize>,
    /// Per sottomappa: (floor, residue).
    sub: Vec<(usize, usize)>,
    coupling: Vec<(usize, usize)>,
}

/// Configurazione del flusso e tabelle precalcolate.
struct Setup {
    ch: usize,
    bs: [usize; 2],
    books: Vec<Book>,
    floors: Vec<Floor>,
    residues: Vec<Residue>,
    maps: Vec<Mapping>,
    /// Per modo: (blocco lungo, mapping).
    modes: Vec<(bool, usize)>,
    mdct: [Mdct; 2],
    /// Pendenze delle finestre (salita) per metà del blocco corto e del lungo.
    slope: [Vec<f32>; 2],
}

/// Oltre 32 canali non è musica: è un'intestazione ostile.
fn setup(id: &[u8], p: &[u8], free: Free) -> Option<Setup> {
    let ch = id[11] as usize;
    let bs = [1usize << (id[28] & 15), 1usize << (id[28] >> 4)];
    if ch == 0 || ch > 32 || bs[0] < 64 || bs[0] > bs[1] || bs[1] > 8192 || !p.starts_with(b"\x05vorbis") {
        return None;
    }
    let mut r = Bits { b: &p[7..], pos: 0 };
    let bs_ = &mut r;
    let mut budget = MAX_VALUES;
    let books = (0..bs_.get(8) + 1).map(|_| Book::parse(bs_, &mut budget, free)).collect::<Option<Vec<_>>>()?;
    let nb = books.len();
    for _ in 0..bs_.get(6) + 1 {
        if bs_.get(16) != 0 {
            return None;
        }
    }
    let mut floors = Vec::new();
    for _ in 0..bs_.get(6) + 1 {
        floors.push(match bs_.get(16) {
            0 => {
                let (order, rate, bark) = (bs_.get(8) as usize, bs_.get(16), bs_.get(16));
                let (amp_bits, amp_off) = (bs_.get(6), bs_.get(8));
                let books = (0..bs_.get(4) + 1).map(|_| bs_.get(8) as usize).collect::<Vec<_>>();
                if books.iter().any(|&b| b >= nb) || order == 0 || rate == 0 || bark == 0 {
                    return None;
                }
                Floor::Zero(Floor0 { order, rate, bark, amp_bits, amp_off, books })
            }
            1 => {
                let part: Vec<usize> = (0..bs_.get(5)).map(|_| bs_.get(4) as usize).collect();
                let ncls = part.iter().max().map_or(0, |&m| m + 1);
                let mut class = Vec::new();
                for _ in 0..ncls {
                    let (dim, sub) = (bs_.get(3) as usize + 1, bs_.get(2));
                    let master = if sub > 0 { bs_.get(8) as usize } else { 0 };
                    let mut bk = [-1i32; 8];
                    for b in bk.iter_mut().take(1 << sub) {
                        *b = bs_.get(8) as i32 - 1;
                    }
                    if master >= nb || bk.iter().any(|&b| b >= nb as i32) {
                        return None;
                    }
                    class.push((dim, sub, master, bk));
                }
                let mult = bs_.get(2) as i32 + 1;
                let rb = bs_.get(4);
                let mut xs = vec![0, 1 << rb];
                for &c in &part {
                    (0..class[c].0).for_each(|_| xs.push(bs_.get(rb) as i32));
                }
                let mut order: Vec<usize> = (0..xs.len()).collect();
                order.sort_by_key(|&i| xs[i]);
                if xs.len() > 65 || order.windows(2).any(|w| xs[w[0]] == xs[w[1]]) {
                    return None;
                }
                let near = (0..xs.len())
                    .map(|i| {
                        let lo = (0..i).filter(|&j| xs[j] < xs[i]).max_by_key(|&j| xs[j]).unwrap_or(0);
                        let hi = (0..i).filter(|&j| xs[j] > xs[i]).min_by_key(|&j| xs[j]).unwrap_or(1);
                        (lo, hi)
                    })
                    .collect();
                Floor::One(Floor1 { part, class, mult, xs, order, near })
            }
            _ => return None,
        });
    }
    let mut residues = Vec::new();
    for _ in 0..bs_.get(6) + 1 {
        let kind = bs_.get(16) as u16;
        let (begin, end, psize) = (bs_.get(24) as usize, bs_.get(24) as usize, bs_.get(24) as usize + 1);
        let (classes, classbook) = (bs_.get(6) as usize + 1, bs_.get(8) as usize);
        let casc: Vec<u32> = (0..classes)
            .map(|_| {
                let lo = bs_.get(3);
                if bs_.get(1) == 1 {
                    bs_.get(5) << 3 | lo
                } else {
                    lo
                }
            })
            .collect();
        let books: Vec<[i32; 8]> = casc
            .iter()
            .map(|&c| core::array::from_fn(|j| if c >> j & 1 == 1 { bs_.get(8) as i32 } else { -1 }))
            .collect();
        if kind > 2 || classbook >= nb || books.iter().flatten().any(|&b| b >= nb as i32) {
            return None;
        }
        residues.push(Residue { kind, begin, end, psize, classes, classbook, books });
    }
    let mut maps = Vec::new();
    for _ in 0..bs_.get(6) + 1 {
        if bs_.get(16) != 0 {
            return None;
        }
        let subs = if bs_.get(1) == 1 { bs_.get(4) as usize + 1 } else { 1 };
        let mut coupling = Vec::new();
        if bs_.get(1) == 1 {
            for _ in 0..bs_.get(8) + 1 {
                let b = ilog(ch as u32 - 1);
                let (m, a) = (bs_.get(b) as usize, bs_.get(b) as usize);
                if m == a || m >= ch || a >= ch {
                    return None;
                }
                coupling.push((m, a));
            }
        }
        if bs_.get(2) != 0 {
            return None;
        }
        let mux = (0..ch).map(|_| if subs > 1 { bs_.get(4) as usize } else { 0 }).collect::<Vec<_>>();
        let sub = (0..subs)
            .map(|_| {
                bs_.get(8);
                (bs_.get(8) as usize, bs_.get(8) as usize)
            })
            .collect::<Vec<_>>();
        if mux.iter().any(|&x| x >= subs) || sub.iter().any(|&(f, r)| f >= floors.len() || r >= residues.len()) {
            return None;
        }
        maps.push(Mapping { mux, sub, coupling });
    }
    let mut modes = Vec::new();
    for _ in 0..bs_.get(6) + 1 {
        let long = bs_.get(1) == 1;
        let (w, t, map) = (bs_.get(16), bs_.get(16), bs_.get(8) as usize);
        if w != 0 || t != 0 || map >= maps.len() {
            return None;
        }
        modes.push((long, map));
    }
    if bs_.get(1) != 1 || bs_.eop() {
        return None;
    }
    let slope = bs.map(|n| {
        (0..n / 2).map(|i| m::sin(FRAC_PI_2 * sq(m::sin((i as f32 + 0.5) / (n / 2) as f32 * FRAC_PI_2)))).collect()
    });
    Some(Setup { ch, bs, books, floors, residues, maps, modes, mdct: bs.map(Mdct::new), slope })
}

fn sq(x: f32) -> f32 {
    x * x
}

// ---------------------------------------------------------------- IMDCT

/// IMDCT di n punti (n/2 coefficienti) via DCT-IV con FFT complessa di n/4 punti.
pub(super) struct Mdct {
    /// Rotazioni prima e dopo la FFT e fattori della FFT.
    pre: Vec<(f32, f32)>,
    post: Vec<(f32, f32)>,
    tw: Vec<(f32, f32)>,
}

impl Mdct {
    pub fn new(n: usize) -> Mdct {
        let (h, mm) = (n / 4, (n / 2) as f32);
        let cs = |a: f32| (m::cos(a), m::sin(a));
        Mdct {
            pre: (0..h).map(|k| cs(PI * (4 * k + 1) as f32 / (4.0 * mm))).collect(),
            post: (0..h).map(|k| cs(PI * k as f32 / mm)).collect(),
            tw: (0..h / 2).map(|k| cs(-2.0 * PI * k as f32 / h as f32)).collect(),
        }
    }

    /// c[k] = Σ x[n] cos(π/M (n + 1/2)(k + 1/2)): è l'inversa di sé stessa, a meno di 2/M.
    fn dct4(&self, x: &[f32]) -> Vec<f32> {
        let mm = x.len();
        let h = mm / 2;
        // DCT-IV: c[2j] = Re W[j], c[M−1−2j] = −Im W[j], W = rotazioni ∘ FFT ∘ rotazioni
        let mut z: Vec<(f32, f32)> = (0..h)
            .map(|k| {
                let (a, b, (c, s)) = (x[2 * k], x[mm - 1 - 2 * k], self.pre[k]);
                (a * c + b * s, b * c - a * s)
            })
            .collect();
        fft(&mut z, &self.tw);
        let mut c = vec![0f32; mm];
        for (j, &(re, im)) in z.iter().enumerate() {
            let (co, si) = self.post[j];
            c[2 * j] = re * co + im * si;
            c[mm - 1 - 2 * j] = re * si - im * co;
        }
        c
    }

    /// X[k] = Σ z[i] cos(2π/n (i + 1/2 + n/4)(k + 1/2)) con `z` lungo n: la diretta, per chi codifica.
    pub fn forward(&self, z: &[f32], x: &mut [f32]) {
        let mm = x.len();
        let h = mm / 2;
        let u: Vec<f32> = (0..mm).map(|i| if i < h { -z[3 * h - 1 - i] - z[3 * h + i] } else { z[i - h] - z[3 * h - 1 - i] }).collect();
        x.copy_from_slice(&self.dct4(&u));
    }

    /// y[i] = Σ x[k] cos(2π/n (i + 1/2 + n/4)(k + 1/2)), senza normalizzazione.
    pub fn inverse(&self, x: &[f32], y: &mut [f32]) {
        let h = x.len() / 2;
        let c = self.dct4(x);
        // IMDCT dalla DCT-IV con le sue simmetrie
        for (i, v) in y.iter_mut().enumerate() {
            *v = match i {
                _ if i < h => c[h + i],
                _ if i < 3 * h => -c[3 * h - 1 - i],
                _ => -c[i - 3 * h],
            };
        }
    }
}

/// FFT complessa in loco (radice 2); `tw[k]` = e^(−2πik/n).
pub(super) fn fft(z: &mut [(f32, f32)], tw: &[(f32, f32)]) {
    let n = z.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            z.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let step = n / len;
        for s in (0..n).step_by(len) {
            for k in 0..len / 2 {
                let (wr, wi) = tw[k * step];
                let (a, b) = (z[s + k], z[s + k + len / 2]);
                let t = (b.0 * wr - b.1 * wi, b.0 * wi + b.1 * wr);
                z[s + k] = (a.0 + t.0, a.1 + t.1);
                z[s + k + len / 2] = (a.0 - t.0, a.1 - t.1);
            }
        }
        len <<= 1;
    }
}

// ---------------------------------------------------------------- pacchetto audio

/// 10^(dB/20) per i 256 gradini del floor 1.
fn inverse_db(y: i32) -> f32 {
    m::exp(0.062_961_31 * (y.clamp(0, 255) - 255) as f32)
}

fn render_point(x0: i32, y0: i32, x1: i32, y1: i32, x: i32) -> i32 {
    let dy = y1 - y0;
    let off = dy.abs() * (x - x0) / (x1 - x0);
    if dy < 0 {
        y0 - off
    } else {
        y0 + off
    }
}

/// Retta di Bresenham da (x0, y0) a (x1, y1) esclusa, moltiplicata nel vettore.
fn render_line(x0: i32, y0: i32, x1: i32, y1: i32, v: &mut [f32]) {
    let (dy, adx) = (y1 - y0, x1 - x0);
    let base = dy / adx;
    let sy = if dy < 0 { base - 1 } else { base + 1 };
    let ady = dy.abs() - base.abs() * adx;
    let (mut y, mut err) = (y0, 0);
    for x in x0..x1.min(v.len() as i32) {
        if x > x0 {
            err += ady;
            if err >= adx {
                err -= adx;
                y += sy;
            } else {
                y += base;
            }
        }
        v[x as usize] *= inverse_db(y);
    }
}

impl Floor1 {
    /// Ampiezze dei punti; `None` se il canale è muto o il pacchetto è finito.
    fn decode(&self, books: &[Book], bs: &mut Bits) -> Option<Vec<i32>> {
        if bs.get(1) == 0 {
            return None;
        }
        let rb = ilog([256, 128, 86, 64][self.mult as usize - 1] - 1);
        let mut y = vec![bs.get(rb) as i32, bs.get(rb) as i32];
        for &c in &self.part {
            let (dim, sub, master, bk) = self.class[c];
            let mut cv = if sub > 0 { books[master].scalar(bs)? } else { 0 };
            for _ in 0..dim {
                let b = bk[(cv & ((1 << sub) - 1)) as usize];
                cv >>= sub;
                y.push(if b >= 0 { books[b as usize].scalar(bs)? as i32 } else { 0 });
            }
        }
        (!bs.eop()).then_some(y)
    }

    /// Curva del floor moltiplicata nello spettro `v`.
    fn apply(&self, y: &[i32], v: &mut [f32]) {
        let range = [256, 128, 86, 64][self.mult as usize - 1];
        let n = self.xs.len();
        let (mut fy, mut used) = (y.to_vec(), vec![true; n]);
        for i in 2..n {
            let (lo, hi) = self.near[i];
            let p = render_point(self.xs[lo], fy[lo], self.xs[hi], fy[hi], self.xs[i]);
            let (val, hr, lr) = (y[i], range - p, p);
            let room = 2 * hr.min(lr);
            if val != 0 {
                (used[lo], used[hi]) = (true, true);
                fy[i] = match () {
                    _ if val >= room && hr > lr => val - lr + p,
                    _ if val >= room => p - val + hr - 1,
                    _ if val & 1 == 1 => p - (val + 1) / 2,
                    _ => p + val / 2,
                };
            } else {
                (used[i], fy[i]) = (false, p);
            }
        }
        let (mut lx, mut ly) = (0, fy[0] * self.mult);
        for &i in &self.order[1..] {
            if used[i] {
                let (hx, hy) = (self.xs[i], fy[i] * self.mult);
                render_line(lx, ly, hx, hy, v);
                (lx, ly) = (hx, hy);
            }
        }
        if (lx as usize) < v.len() {
            render_line(lx, ly, v.len() as i32, ly, v);
        }
    }
}

impl Floor0 {
    fn decode(&self, books: &[Book], bs: &mut Bits) -> Option<(u32, Vec<f32>)> {
        let amp = bs.get(self.amp_bits);
        if amp == 0 {
            return None;
        }
        let book = books.get(*self.books.get(bs.get(ilog(self.books.len() as u32)) as usize)?)?;
        let mut c = Vec::with_capacity(self.order + book.dim);
        while c.len() < self.order {
            let last = c.last().copied().unwrap_or(0.0);
            c.extend(book.vector(bs)?.iter().map(|v| v + last));
            if book.dim == 0 || bs.eop() {
                return None;
            }
        }
        c.truncate(self.order);
        Some((amp, c))
    }

    /// Curva LSP moltiplicata nello spettro `v`.
    fn apply(&self, amp: u32, coef: &[f32], v: &mut [f32]) {
        let bark = |x: f32| 13.1 * atan(0.00074 * x) + 2.24 * atan(0.000_000_018_5 * x * x) + 0.0001 * x;
        let n = v.len();
        let scale = self.bark as f32 / bark(0.5 * self.rate as f32);
        let map = |i: usize| ((bark(self.rate as f32 * i as f32 / (2 * n) as f32) * scale) as u32).min(self.bark - 1);
        let cosc: Vec<f32> = coef.iter().map(|&c| m::cos(c)).collect();
        let mut i = 0;
        while i < n {
            let k = map(i);
            let w = m::cos(PI * k as f32 / self.bark as f32);
            let prod = |s: usize| cosc.iter().skip(s).step_by(2).fold(1.0, |a, &c| a * 4.0 * sq(c - w));
            let (p, q) = if self.order & 1 == 1 {
                ((1.0 - w * w) * prod(1), 0.25 * prod(0))
            } else {
                ((1.0 - w) / 2.0 * prod(1), (1.0 + w) / 2.0 * prod(0))
            };
            let a = amp as f32 * self.amp_off as f32 / ((1u64 << self.amp_bits) - 1) as f32 / m::sqrt(p + q);
            let f = m::exp(0.115_129_25 * (a - self.amp_off as f32));
            while i < n && map(i) == k {
                v[i] *= f;
                i += 1;
            }
        }
    }
}

/// atan senza libm (errore ~1e-5).
fn atan(x: f32) -> f32 {
    let (a, inv) = if x.abs() > 1.0 { (1.0 / x, true) } else { (x, false) };
    let s = a * a;
    let r = a * (0.999_866 + s * (-0.330_299_5 + s * (0.180_141 + s * (-0.085_133 + s * 0.020_835_1))));
    if !inv {
        r
    } else if x > 0.0 {
        FRAC_PI_2 - r
    } else {
        -FRAC_PI_2 - r
    }
}

impl Residue {
    /// Residuo dei canali `vs` (già azzerati); `skip`: canali da non decodificare.
    fn decode(&self, books: &[Book], bs: &mut Bits, vs: &mut [Vec<f32>], skip: &[bool]) {
        if self.kind == 2 {
            if skip.iter().all(|&s| s) {
                return;
            }
            let (ch, n) = (vs.len(), vs[0].len());
            let mut one = [vec![0f32; n * ch]];
            self.part(books, bs, &mut one, &[false], 1);
            for (i, x) in one[0].iter().enumerate() {
                vs[i % ch][i / ch] = *x;
            }
        } else {
            self.part(books, bs, vs, skip, self.kind);
        }
    }

    fn part(&self, books: &[Book], bs: &mut Bits, vs: &mut [Vec<f32>], skip: &[bool], kind: u16) {
        let size = vs[0].len();
        let (begin, end) = (self.begin.min(size), self.end.min(size));
        let parts = end.saturating_sub(begin) / self.psize;
        let cb = &books[self.classbook];
        let per = cb.dim.max(1);
        let mut cls = vec![vec![0u8; parts]; vs.len()];
        for pass in 0..8 {
            let mut p = 0;
            while p < parts {
                if pass == 0 {
                    for (c, cl) in cls.iter_mut().enumerate() {
                        if skip[c] {
                            continue;
                        }
                        let Some(mut t) = cb.scalar(bs) else { return };
                        // le classi oltre l'ultima partizione si saltano: 32 divisioni azzerano qualunque codice
                        let n = per.min(parts - p);
                        (n..per).take(32).for_each(|_| t /= self.classes as u32);
                        for c in cl[p..p + n].iter_mut().rev() {
                            *c = (t % self.classes as u32) as u8;
                            t /= self.classes as u32;
                        }
                    }
                }
                for _ in 0..per {
                    if p >= parts {
                        break;
                    }
                    for (c, v) in vs.iter_mut().enumerate() {
                        let b = self.books[cls[c][p] as usize][pass];
                        if skip[c] || b < 0 {
                            continue;
                        }
                        let book = &books[b as usize];
                        let (off, dim) = (begin + p * self.psize, book.dim);
                        if dim == 0 {
                            return;
                        }
                        if kind == 0 {
                            let step = self.psize / dim;
                            for i in 0..step {
                                let Some(e) = book.vector(bs) else { return };
                                for (j, x) in e.iter().enumerate() {
                                    v[off + i + j * step] += x;
                                }
                            }
                        } else {
                            let mut i = 0;
                            while i < self.psize {
                                let Some(e) = book.vector(bs) else { return };
                                for x in e.iter().take(self.psize - i) {
                                    v[off + i] += x;
                                    i += 1;
                                }
                            }
                        }
                        if bs.eop() {
                            return;
                        }
                    }
                    p += 1;
                }
            }
        }
    }
}

/// Stato del flusso fra un pacchetto e l'altro.
struct Dsp {
    /// Metà destra (già finestrata) del blocco precedente; 0 = nessun blocco ancora.
    prev: Vec<Vec<f32>>,
    pn: usize,
    /// Campioni del pacchetto appena decodificato, per canale.
    pcm: Vec<Vec<f32>>,
}

impl Dsp {
    fn new(ch: usize) -> Dsp {
        Dsp { prev: vec![Vec::new(); ch], pn: 0, pcm: vec![Vec::new(); ch] }
    }
}

impl Setup {
    /// Dimensione del blocco di un pacchetto audio, senza decodificarlo.
    fn blocksize(&self, pk: &[u8]) -> Option<usize> {
        let mut bs = Bits { b: pk, pos: 0 };
        if bs.get(1) != 0 {
            return None;
        }
        let &(long, _) = self.modes.get(bs.get(ilog(self.modes.len() as u32 - 1)) as usize)?;
        Some(self.bs[long as usize])
    }

    /// Decodifica un pacchetto; restituisce i campioni per canale messi in `d.pcm`.
    fn audio(&self, pk: &[u8], d: &mut Dsp) -> Option<usize> {
        let mut bs = Bits { b: pk, pos: 0 };
        if bs.get(1) != 0 {
            return None;
        }
        let &(long, mi) = self.modes.get(bs.get(ilog(self.modes.len() as u32 - 1)) as usize)?;
        let (pl, nl) = if long { (bs.get(1) == 1, bs.get(1) == 1) } else { (false, false) };
        let map = &self.maps[mi];
        let n = self.bs[long as usize];
        let n2 = n / 2;
        // floor
        enum F {
            One(Vec<i32>),
            Zero(u32, Vec<f32>),
        }
        let mut fl: Vec<Option<F>> = (0..self.ch)
            .map(|c| match &self.floors[map.sub[map.mux[c]].0] {
                Floor::One(f) => f.decode(&self.books, &mut bs).map(F::One),
                Floor::Zero(f) => f.decode(&self.books, &mut bs).map(|(a, c)| F::Zero(a, c)),
            })
            .collect();
        let mut skip: Vec<bool> = fl.iter().map(Option::is_none).collect();
        for &(a, b) in &map.coupling {
            if !skip[a] || !skip[b] {
                (skip[a], skip[b]) = (false, false);
            }
        }
        // residuo per sottomappa
        let mut spec = vec![vec![0f32; n2]; self.ch];
        for (s, &(_, r)) in map.sub.iter().enumerate() {
            let chs: Vec<usize> = (0..self.ch).filter(|&c| map.mux[c] == s).collect();
            let mut vs: Vec<Vec<f32>> = chs.iter().map(|_| vec![0f32; n2]).collect();
            let sk: Vec<bool> = chs.iter().map(|&c| skip[c]).collect();
            self.residues[r].decode(&self.books, &mut bs, &mut vs, &sk);
            for (k, &c) in chs.iter().enumerate() {
                spec[c] = core::mem::take(&mut vs[k]);
            }
        }
        // accoppiamento inverso
        for &(mc, ac) in map.coupling.iter().rev() {
            let (mut mv, mut av) = (core::mem::take(&mut spec[mc]), core::mem::take(&mut spec[ac]));
            for (m, a) in mv.iter_mut().zip(&mut av) {
                (*m, *a) = match (*m > 0.0, *a > 0.0) {
                    (true, true) => (*m, *m - *a),
                    (true, false) => (*m + *a, *m),
                    (false, true) => (*m, *m + *a),
                    (false, false) => (*m - *a, *m),
                };
            }
            (spec[mc], spec[ac]) = (mv, av);
        }
        // floor × residuo, IMDCT, finestra, sovrapposizione
        let (ln, rn) = (if long && !pl { self.bs[0] } else { n } / 2, if long && !nl { self.bs[0] } else { n } / 2);
        let (ls, rs) = (n / 4 - ln / 2, 3 * n / 4 - rn / 2);
        let (sl, sr) = (&self.slope[(ln == self.bs[1] / 2) as usize], &self.slope[(rn == self.bs[1] / 2) as usize]);
        let out = if d.pn == 0 { 0 } else { d.pn / 4 + n / 4 };
        let mut y = vec![0f32; n];
        for c in 0..self.ch {
            let v = &mut spec[c];
            match fl[c].take() {
                Some(F::One(yv)) => match &self.floors[map.sub[map.mux[c]].0] {
                    Floor::One(f) => f.apply(&yv, v),
                    Floor::Zero(_) => unreachable!(),
                },
                Some(F::Zero(a, co)) => match &self.floors[map.sub[map.mux[c]].0] {
                    Floor::Zero(f) => f.apply(a, &co, v),
                    Floor::One(_) => unreachable!(),
                },
                None => v.fill(0.0),
            }
            self.mdct[long as usize].inverse(v, &mut y);
            y[..ls].fill(0.0);
            for (i, w) in sl.iter().enumerate() {
                y[ls + i] *= w;
            }
            for (i, w) in sr.iter().rev().enumerate() {
                y[rs + i] *= w;
            }
            y[rs + rn..].fill(0.0);
            let pcm = &mut d.pcm[c];
            pcm.clear();
            let prev = &d.prev[c];
            let off = (n / 4) as isize - (d.pn / 4) as isize;
            for t in 0..out {
                let a = prev.get(t).copied().unwrap_or(0.0);
                let k = t as isize + off;
                pcm.push(a + if k >= 0 { y[k as usize] } else { 0.0 });
            }
            d.prev[c].clear();
            d.prev[c].extend_from_slice(&y[n2..]);
        }
        d.pn = n;
        Some(out)
    }
}

// ---------------------------------------------------------------- flusso

/// Ordine dei canali Vorbis → WAV/ffmpeg (fino a 8 canali).
const ORDER: [[usize; 8]; 8] = [
    [0, 0, 0, 0, 0, 0, 0, 0],
    [0, 1, 0, 0, 0, 0, 0, 0],
    [0, 2, 1, 0, 0, 0, 0, 0],
    [0, 1, 2, 3, 0, 0, 0, 0],
    [0, 2, 1, 3, 4, 0, 0, 0],
    [0, 2, 1, 5, 3, 4, 0, 0],
    [0, 2, 1, 6, 5, 3, 4, 0],
    [0, 2, 1, 7, 5, 6, 3, 4],
];

/// Decodificatore a pacchetti: `next_frame` dà i campioni i16 interlacciati (ordine WAV).
/// `B` è chi tiene i byte: `&[u8]` in prestito o `Vec<u8>` per un flusso che vive da solo.
pub struct VorbisDecoder<B: AsRef<[u8]>> {
    b: B,
    ogg: Ogg,
    pub rate: u32,
    pub channels: u16,
    pub tags: Tags,
    s: Box<Setup>,
    d: Dsp,
    /// Granule del prossimo campione: le negative si scartano (ritardo dell'encoder).
    pos: i64,
    /// Primo granule da emettere: 0, o dove ha chiesto `seek`.
    from: i64,
    /// Inizio dell'audio (per `seek`) e fotogrammi in tutto.
    start: (Ogg, i64),
    total: u64,
    out: Vec<i16>,
}

impl<B: AsRef<[u8]>> VorbisDecoder<B> {
    pub fn new(data: B) -> Result<VorbisDecoder<B>> {
        let b = data.as_ref();
        // altri codec in Ogg (Opus, FLAC): non ancora
        let mut ogg = Ogg::new(b, b"\x01vorbis").ok_or(Error::Unsupported)?;
        let id = ogg.packet(b).ok_or(Error::Eof)?.0;
        if id.len() < 30 || id[7..11] != [0; 4] {
            return Err(Error::Corrupt);
        }
        let rate = u32::from_le_bytes([id[12], id[13], id[14], id[15]]);
        let mut tags = Tags::default();
        match ogg.packet(b) {
            Some((c, _)) if c.starts_with(b"\x03vorbis") => comments(&c[7..], &mut tags),
            _ => return Err(Error::Corrupt),
        }
        let s = Box::new(setup(&id, &ogg.packet(b).ok_or(Error::Eof)?.0, Free::default()).ok_or(Error::Corrupt)?);
        if rate == 0 {
            return Err(Error::Corrupt);
        }
        // la granule della prima pagina audio contro i campioni che ne escono dà il taglio iniziale
        let (mut o, mut n, mut prev, mut pos) = (ogg.clone(), 0i64, 0, 0);
        while let Some((pk, g)) = o.packet(b) {
            if let Some(x) = s.blocksize(&pk) {
                n += if prev > 0 { (prev / 4 + x / 4) as i64 } else { 0 };
                prev = x;
            }
            if let Some(g) = g {
                // se la prima pagina è anche l'ultima, la granule taglia la fine, non l'inizio
                pos = if o.eos { 0 } else { g - n };
                break;
            }
        }
        let total = (ogg.last_granule(b) - pos.max(0)).max(0) as u64;
        let ch = s.ch;
        let d = Dsp::new(ch);
        Ok(VorbisDecoder { start: (ogg.clone(), pos), ogg, rate, channels: ch as u16, tags, s, d, pos, from: 0, total, out: Vec::new(), b: data })
    }

    /// Fotogrammi in tutto, dalla granule dell'ultima pagina.
    pub fn frames(&self) -> u64 {
        self.total
    }

    /// Riparte dal fotogramma `t`: salta i pacchetti contandone i campioni e decodifica
    /// solo l'ultimo prima, che serve alla sovrapposizione.
    pub fn seek(&mut self, t: u64) {
        let b = self.b.as_ref();
        (self.ogg, self.pos) = self.start.clone();
        let target = (t.min(1 << 40) as i64) + self.pos.max(0);
        self.from = target;
        self.d.pn = 0;
        self.d.prev.iter_mut().for_each(Vec::clear);
        let (mut prev, mut back) = (0, self.ogg.clone());
        loop {
            let here = self.ogg.clone();
            let Some((pk, _)) = self.ogg.packet(b) else { break };
            let Some(x) = self.s.blocksize(&pk) else { continue };
            let n = if prev > 0 { (prev / 4 + x / 4) as i64 } else { 0 };
            if self.pos + n > target {
                // questo pacchetto dà campioni utili: si riparte dal precedente (0 campioni)
                self.ogg = back;
                break;
            }
            (prev, back) = (x, here);
            self.pos += n;
        }
    }

    /// Campioni interlacciati del prossimo pacchetto; `None` alla fine.
    pub fn next_frame(&mut self) -> Option<&[i16]> {
        let b = self.b.as_ref();
        loop {
            let (pk, g) = self.ogg.packet(b)?;
            let Some(n) = self.s.audio(&pk, &mut self.d) else { continue };
            let (start, mut end) = (self.pos, self.pos + n as i64);
            self.pos = end;
            if let (Some(g), true) = (g, self.ogg.eos) {
                end = end.min(g);
            }
            let (a, b) = ((self.from - start).clamp(0, n as i64) as usize, (end - start).clamp(0, n as i64) as usize);
            if a >= b {
                continue;
            }
            let ch = self.s.ch;
            let order = if ch <= 8 { &ORDER[ch - 1][..ch] } else { &[] };
            self.out.clear();
            for t in a..b {
                for c in 0..ch {
                    self.out.push(super::mp3::pcm16(self.d.pcm[*order.get(c).unwrap_or(&c)][t]));
                }
            }
            break;
        }
        Some(&self.out)
    }
}

pub fn decode(b: &[u8]) -> Result<Pcm> {
    let mut d = VorbisDecoder::new(b)?;
    let mut data = reserve(d.frames() * d.channels as u64, b.len());
    while let Some(f) = d.next_frame() {
        if data.len() + f.len() > MAX_SAMPLES {
            break;
        }
        data.extend_from_slice(f);
    }
    Ok(Pcm { rate: d.rate, channels: d.channels, data })
}

/// Durata dalla granule dell'ultima pagina, senza decodificare.
pub fn meta(b: &[u8]) -> Result<Meta> {
    let d = VorbisDecoder::new(b)?;
    Ok(Meta { rate: d.rate, channels: d.channels, bits: 16, frames: d.frames() })
}

pub fn tags(b: &[u8]) -> Tags {
    VorbisDecoder::new(b).map(|d| d.tags).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::mp3::tests::check;

    macro_rules! fx {
        ($n:literal, $len:expr) => {
            (
                $n,
                include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/", $n)) as &[u8],
                include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/", $n, ".flac")) as &[u8],
                $len,
            )
        };
    }

    /// libvorbis (con copertina nei commenti), l'encoder nativo di ffmpeg (riferimento di libvorbis:
    /// il decoder nativo di ffmpeg sbaglia il secondo canale di questi file), mono, 8 kHz, 5.1.
    /// La lunghezza è quella dell'originale: ffmpeg sui flussi di una sola pagina taglia male.
    const FILES: [(&str, &[u8], &[u8], usize); 5] = [
        fx!("vo_lib44.ogg", 26460),
        fx!("vo_nat44.ogg", 26496),
        fx!("vo_lib22m.ogg", 22050),
        fx!("vo_lib8m.ogg", 12000),
        fx!("vo_lib51.ogg", 9600),
    ];

    #[test]
    fn ffmpeg_fixtures() {
        for (n, f, r, len) in FILES {
            let p = decode(f).unwrap();
            assert_eq!(p.frames(), len, "{n}");
            check(n, &p, r, 40.0, false);
            let mut d = VorbisDecoder::new(f).unwrap();
            let mut all = Vec::new();
            while let Some(x) = d.next_frame() {
                all.extend_from_slice(x);
            }
            assert_eq!(all, p.data, "{n}");
            assert_eq!(meta(f).unwrap().frames as usize, len, "{n}");
        }
    }

    /// Una granule della prima pagina audio minore dei campioni che ne escono scarta l'inizio.
    #[test]
    fn start_trim() {
        let f = FILES[2].1;
        let p = f.windows(4).enumerate().filter(|w| w.1 == b"OggS").nth(2).unwrap().0;
        let g = i64::from_le_bytes(f[p + 6..p + 14].try_into().unwrap());
        let mut x = f.to_vec();
        x[p + 6..p + 14].copy_from_slice(&(g - 300).to_le_bytes());
        let (a, b) = (decode(f).unwrap().data, decode(&x).unwrap().data);
        assert_eq!(b.len(), a.len());
        assert_eq!(b[..a.len() - 300], a[300..]);
    }

    #[test]
    fn comments_and_cover() {
        let t = crate::audio::tags(FILES[0].1);
        assert_eq!((t.title.as_str(), t.artist.as_str(), t.album.as_str()), ("Prova – Città", "Trio_Aurora", "Album"));
        assert_eq!((t.year, t.track, t.genre.as_str()), (2024, 3, "Jazz"));
        let c = t.cover.unwrap();
        assert!(c.starts_with(&[0xFF, 0xD8]) && c.len() == 685);
    }

    #[test]
    fn imdct_matches_definition() {
        for n in [64usize, 256, 2048] {
            let x: Vec<f32> = (0..n / 2).map(|k| m::sin(k as f32 * 0.37) + (k % 7) as f32 * 0.1).collect();
            let mut y = vec![0f32; n];
            Mdct::new(n).inverse(&x, &mut y);
            for (i, &v) in y.iter().enumerate() {
                let r: f64 = x
                    .iter()
                    .enumerate()
                    .map(|(k, &a)| {
                        let t = 2.0 * core::f64::consts::PI / n as f64
                            * (i as f64 + 0.5 + n as f64 / 4.0)
                            * (k as f64 + 0.5);
                        a as f64 * m::cos((t % (2.0 * core::f64::consts::PI)) as f32) as f64
                    })
                    .sum();
                assert!((v as f64 - r).abs() < 1e-3 * n as f64, "{n} {i}: {v} {r}");
            }
        }
    }

    #[test]
    fn bad_input() {
        for (_, f, _, _) in FILES {
            let mut s = 1u32;
            for k in 0..40 {
                let mut x = f.to_vec();
                if k % 3 == 0 {
                    x.truncate(k * 37 % f.len());
                } else {
                    for _ in 0..8 {
                        s = s.wrapping_mul(1103515245).wrapping_add(12345);
                        let i = (s >> 8) as usize % x.len();
                        x[i] ^= (s >> 3) as u8;
                    }
                }
                let _ = decode(&x);
                let _ = meta(&x);
                let _ = tags(&x);
            }
        }
    }
}

/// Vorbis a pacchetti, per i contenitori che non sono Ogg (Matroska/WebM): i tre header stanno
/// nel CodecPrivate col lacing Xiph. `decode` dà i campioni i16 interlacciati (ordine WAV).
pub struct VorbisPackets {
    s: Box<Setup>,
    d: Dsp,
    pub rate: u32,
    pub channels: u16,
}

impl VorbisPackets {
    /// `free`: la memoria che resta per le tabelle.
    pub fn new(codec_private: &[u8], free: Free) -> Result<VorbisPackets> {
        let h = crate::container::xiph_split(codec_private).filter(|h| h.len() == 3).ok_or(Error::Corrupt)?;
        let id = h[0];
        if id.len() < 30 || !id.starts_with(b"\x01vorbis") {
            return Err(Error::Corrupt);
        }
        let s = Box::new(setup(id, h[2], free).ok_or(Error::Corrupt)?);
        let ch = s.ch;
        Ok(VorbisPackets { rate: u32::from_le_bytes([id[12], id[13], id[14], id[15]]), channels: ch as u16, s, d: Dsp::new(ch) })
    }
}

impl crate::codec::AudioDecoder for VorbisPackets {
    fn rate(&self) -> u32 {
        self.rate
    }
    fn channels(&self) -> u16 {
        self.channels
    }
    /// Lo dicono i tempi dei pacchetti.
    fn samples(&self, _: &[u8]) -> usize {
        0
    }
    /// Il primo pacchetto serve solo alla sovrapposizione.
    fn warm(&self) -> (usize, usize) {
        (0, 1)
    }
    fn decode(&mut self, pk: &[u8], out: &mut Vec<i32>) -> Result<()> {
        let n = self.s.audio(pk, &mut self.d).unwrap_or(0);
        let ch = self.s.ch;
        let order = if ch <= 8 { &ORDER[ch - 1][..ch] } else { &[] };
        for t in 0..n {
            out.extend((0..ch).map(|c| (self.d.pcm[*order.get(c).unwrap_or(&c)][t] * 2_147_483_648.0) as i32)); // la conversione satura
        }
        Ok(())
    }
    fn reset(&mut self) {
        self.d = Dsp::new(self.s.ch);
    }
}
