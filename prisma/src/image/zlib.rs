//! Deflate/zlib (RFC 1950/1951): inflate completo e deflate con LZ77 a catene di
//! hash, matching pigro e blocchi Huffman dinamici/fissi/stored scelti a costo minimo.
//! Anche crc32/adler32 e il lettore di bit LSB-first condiviso con VP8L.
use crate::{Error, Result};
use alloc::{vec, vec::Vec};

// ---------------------------------------------------------------- checksum

/// Le tabelle dopo la prima valgono per un byte seguito da 1, 2 o 3 zeri: si va a 4 byte per volta.
const fn crc_table() -> [[u32; 256]; 4] {
    let mut t = [[0u32; 256]; 4];
    let mut i = 0;
    while i < 1024 {
        let (k, b) = (i / 256, i % 256);
        t[k][b] = if k > 0 {
            let c = t[k - 1][b];
            t[0][(c & 0xFF) as usize] ^ c >> 8
        } else {
            let (mut c, mut n) = (b as u32, 0);
            while n < 8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ c >> 1 } else { c >> 1 };
                n += 1;
            }
            c
        };
        i += 1;
    }
    t
}
static CRC: [[u32; 256]; 4] = crc_table();

/// CRC-32 (PNG, zip) continuando da `crc` (0 all'inizio).
pub fn crc32(crc: u32, data: &[u8]) -> u32 {
    let words = data.chunks_exact(4);
    let rest = words.remainder();
    let at = |k: usize, c: u32| CRC[k][(c & 0xFF) as usize];
    let c = words.fold(!crc, |c, w| {
        let c = c ^ u32::from_le_bytes([w[0], w[1], w[2], w[3]]);
        at(3, c) ^ at(2, c >> 8) ^ at(1, c >> 16) ^ at(0, c >> 24)
    });
    !rest.iter().fold(c, |c, &b| at(0, c ^ b as u32) ^ c >> 8)
}

/// CRC-32 di due pezzi di seguito, dai CRC di ognuno e da quanto è lungo il secondo: serve a chi scrive l'inizio per ultimo.
pub fn crc32_join(a: u32, b: u32, mut len_b: u64) -> u32 {
    // Prodotto di due polinomi modulo quello del CRC: il bit più alto è il termine noto.
    let mul = |a: u32, mut b: u32| {
        (0..32).rev().fold(0, |p, i| {
            let q = p ^ b & (a >> i & 1).wrapping_neg();
            b = b >> 1 ^ 0xEDB8_8320 & (b & 1).wrapping_neg();
            q
        })
    };
    // Accodare `len_b` byte vale moltiplicare per x^8 tante volte.
    let (mut c, mut x) = (a, 1 << 23);
    while len_b > 0 {
        if len_b & 1 == 1 {
            c = mul(x, c);
        }
        x = mul(x, x);
        len_b >>= 1;
    }
    c ^ b
}

/// Adler-32 (zlib) continuando da `a` (1 all'inizio).
pub fn adler32(a: u32, data: &[u8]) -> u32 {
    let (mut s1, mut s2) = (a & 0xFFFF, a >> 16);
    for chunk in data.chunks(5552) {
        for &b in chunk {
            s1 += b as u32;
            s2 += s1;
        }
        s1 %= 65521;
        s2 %= 65521;
    }
    s2 << 16 | s1
}

// ---------------------------------------------------------------- bit reader

/// Lettore di bit LSB-first. Oltre la fine legge zeri; `over()` segnala lo sforamento.
pub(crate) struct Bits<'a> {
    d: &'a [u8],
    pos: usize,
    buf: u64,
    n: u32,
}

impl<'a> Bits<'a> {
    pub fn new(d: &'a [u8]) -> Self {
        Bits { d, pos: 0, buf: 0, n: 0 }
    }
    #[inline]
    fn fill(&mut self) {
        if let Some(d) = self.d.get(self.pos..self.pos + 8) {
            // tutti in un colpo: i bit di troppo si rileggeranno uguali
            self.buf |= u64::from_le_bytes([d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]]) << self.n;
            self.pos += (63 - self.n as usize) / 8;
            self.n |= 56;
            return;
        }
        while self.n <= 56 {
            let b = self.d.get(self.pos).copied().unwrap_or(0);
            self.buf |= (b as u64) << self.n;
            self.pos += 1;
            self.n += 8;
        }
    }
    #[inline]
    pub fn peek(&mut self, n: u32) -> u32 {
        if self.n < n {
            self.fill();
        }
        (self.buf & ((1u64 << n) - 1)) as u32
    }
    #[inline]
    pub fn skip(&mut self, n: u32) {
        self.buf >>= n;
        self.n -= n;
    }
    #[inline]
    pub fn get(&mut self, n: u32) -> u32 {
        let v = self.peek(n);
        self.skip(n);
        v
    }
    /// Vero se si è letto oltre la fine dei dati.
    pub fn over(&self) -> bool {
        self.pos * 8 > self.d.len() * 8 + self.n as usize
    }
    /// Scarta i bit fino al byte e restituisce la posizione in byte.
    fn align(&mut self) -> usize {
        let r = self.n % 8;
        self.skip(r);
        self.pos - (self.n / 8) as usize
    }
    fn seek(&mut self, p: usize) {
        self.pos = p;
        self.buf = 0;
        self.n = 0;
    }
}

// ---------------------------------------------------------------- huffman decode

const FAST: u32 = 10;

/// Decodificatore Huffman canonico (codici fino a 15 bit): tabella diretta fino a
/// 10 bit (non più lunga del codice più lungo) più ricerca canonica per i codici lunghi.
pub(crate) struct Huff {
    fast: Vec<u16>,
    bits: u32,
    count: [u16; 16],
    sym: Vec<u16>,
    single: Option<u16>,
}

impl Huff {
    /// Costruisce dai bit-length per simbolo. Rifiuta codici sovra-sottoscritti.
    pub fn new(lens: &[u8]) -> Result<Huff> {
        Self::build(lens, false)
    }
    /// Variante VP8L: un solo simbolo usato si legge con zero bit.
    pub fn new_vp8l(lens: &[u8]) -> Result<Huff> {
        Self::build(lens, true)
    }
    fn build(lens: &[u8], zero_single: bool) -> Result<Huff> {
        let mut count = [0u16; 16];
        for &l in lens {
            count[l as usize] += 1;
        }
        count[0] = 0;
        let mut left = 1i32;
        for &c in &count[1..] {
            left = left * 2 - c as i32;
            if left < 0 {
                return Err(Error::Corrupt);
            }
        }
        let mut offs = [0u16; 16];
        for l in 1..15 {
            offs[l + 1] = offs[l] + count[l];
        }
        let mut sym = vec![0u16; lens.len()];
        for (s, &l) in lens.iter().enumerate() {
            if l != 0 {
                sym[offs[l as usize] as usize] = s as u16;
                offs[l as usize] += 1;
            }
        }
        let n: usize = count.iter().map(|&c| c as usize).sum();
        sym.truncate(n);
        let single = if n == 1 && zero_single { Some(sym[0]) } else { None };
        // VP8L può avere migliaia di gruppi di codici: tabelle piccole per alfabeti piccoli
        let bits = if single.is_some() { 0 } else { (1..=FAST).rev().find(|&l| count[l as usize] > 0).unwrap_or(0) };
        let mut fast = vec![0u16; 1 << bits];
        let (mut code, mut i) = (0u32, 0usize);
        for l in 1..=bits {
            for _ in 0..count[l as usize] {
                let r = code.reverse_bits() >> (32 - l);
                let e = sym[i] << 4 | l as u16;
                let mut k = r;
                while k < 1 << bits {
                    fast[k as usize] = e;
                    k += 1 << l;
                }
                code += 1;
                i += 1;
            }
            code <<= 1;
        }
        Ok(Huff { fast, bits, count, sym, single })
    }

    #[inline]
    pub fn read(&self, b: &mut Bits) -> Result<u16> {
        if let Some(s) = self.single {
            return Ok(s); // VP8L: un solo simbolo = codice di lunghezza zero
        }
        let e = self.fast[b.peek(self.bits) as usize];
        if e != 0 {
            b.skip((e & 15) as u32);
            return Ok(e >> 4);
        }
        let (mut code, mut first, mut idx) = (0i32, 0i32, 0i32);
        for l in 1..16 {
            code |= b.get(1) as i32;
            let c = self.count[l] as i32;
            if code - c < first {
                return Ok(self.sym[(idx + code - first) as usize]);
            }
            idx += c;
            first = (first + c) << 1;
            code <<= 1;
        }
        Err(Error::Corrupt)
    }
}

// ---------------------------------------------------------------- inflate

const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LEN_EXTRA: [u8; 29] =
    [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] =
    [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];
/// Ordine delle lunghezze del codice dei codici (deflate).
const CL_ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];

fn fixed_lens() -> ([u8; 288], [u8; 30]) {
    let mut l = [8u8; 288];
    l[144..256].fill(9);
    l[256..280].fill(7);
    (l, [5u8; 30])
}

/// Quanto può essere lontano quello che un flusso deflate richiama.
const BACK: usize = 32 << 10;

/// Byte che escono: tutti in `v`, oppure solo gli ultimi, se c'è chi li prende via via.
struct Flow<'a> {
    v: Vec<u8>,
    /// Oltre questa lunghezza di `v` si passa da `full`.
    top: usize,
    /// Byte che possono ancora uscire oltre a quelli in `v`.
    left: usize,
    /// Quanti di `v` sono già stati dati a `to`.
    sent: usize,
    to: Option<&'a mut dyn FnMut(&[u8]) -> Result<()>>,
}

impl<'a> Flow<'a> {
    /// In coda a `v`, lungo al più `max`.
    fn whole(v: Vec<u8>, max: usize) -> Flow<'a> {
        Flow { v, top: max, left: 0, sent: 0, to: None }
    }

    /// `v` è arrivato al tetto: errore, o si danno via i byte nuovi e restano gli ultimi.
    #[cold]
    fn full(&mut self) -> Result<()> {
        if self.to.is_none() || self.v.len() - self.top > self.left {
            return Err(Error::Unsupported);
        }
        self.give()?;
        let gone = self.v.len() - BACK;
        self.v.drain(..gone);
        self.sent = BACK;
        // `top` + `left` è quanto può ancora diventare lungo `v`
        let most = self.top + self.left - gone;
        self.top = most.min(4 * BACK);
        self.left = most - self.top;
        Ok(())
    }

    fn give(&mut self) -> Result<()> {
        match &mut self.to {
            Some(to) => to(&self.v[self.sent..]),
            None => Ok(()),
        }
    }
}

/// Decomprime un flusso deflate grezzo di al più `max` byte (oltre: `Unsupported`,
/// niente bombe di decompressione).
pub fn inflate(data: &[u8], max: usize) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(max.min(data.len().saturating_mul(4)));
    inflate_after(&mut out, data, max)?;
    Ok(out)
}

/// Come `inflate`, in coda a `out`: il flusso può richiamare quello che c'è già, e `max` è la lunghezza
/// finale. Restituisce i byte consumati.
pub fn inflate_after(out: &mut Vec<u8>, data: &[u8], max: usize) -> Result<usize> {
    let mut o = Flow::whole(core::mem::take(out), max);
    let n = run(data, &mut o);
    *out = o.v;
    n
}

fn run(data: &[u8], out: &mut Flow) -> Result<usize> {
    let mut b = Bits::new(data);
    loop {
        let last = b.get(1);
        match b.get(2) {
            0 => {
                let p = b.align();
                let h = data.get(p..p + 4).ok_or(Error::Eof)?;
                let len = u16::from_le_bytes([h[0], h[1]]);
                if len != !u16::from_le_bytes([h[2], h[3]]) {
                    return Err(Error::Corrupt);
                }
                out.v.extend_from_slice(data.get(p + 4..p + 4 + len as usize).ok_or(Error::Eof)?);
                b.seek(p + 4 + len as usize);
            }
            1 => {
                let (l, d) = fixed_lens();
                block(&mut b, out, &Huff::new(&l)?, &Huff::new(&d)?)?;
            }
            2 => {
                let hlit = b.get(5) as usize + 257;
                let hdist = b.get(5) as usize + 1;
                let hclen = b.get(4) as usize + 4;
                let mut cl = [0u8; 19];
                for &i in &CL_ORDER[..hclen] {
                    cl[i] = b.get(3) as u8;
                }
                let ch = Huff::new(&cl)?;
                let mut lens = vec![0u8; hlit + hdist];
                let mut i = 0;
                while i < lens.len() {
                    let s = ch.read(&mut b)?;
                    let (v, n) = match s {
                        0..=15 => (s as u8, 1),
                        16 => (*lens.get(i.wrapping_sub(1)).ok_or(Error::Corrupt)?, 3 + b.get(2)),
                        17 => (0, 3 + b.get(3)),
                        _ => (0, 11 + b.get(7)),
                    };
                    let e = i + n as usize;
                    lens.get_mut(i..e).ok_or(Error::Corrupt)?.fill(v);
                    i = e;
                    if b.over() {
                        return Err(Error::Eof);
                    }
                }
                if lens[256] == 0 {
                    return Err(Error::Corrupt);
                }
                block(&mut b, out, &Huff::new(&lens[..hlit])?, &Huff::new(&lens[hlit..])?)?;
            }
            _ => return Err(Error::Corrupt),
        }
        if b.over() {
            return Err(Error::Eof);
        }
        if out.v.len() > out.top {
            out.full()?;
        }
        if last == 1 {
            return Ok(b.align());
        }
    }
}

fn block(b: &mut Bits, o: &mut Flow, lit: &Huff, dist: &Huff) -> Result<()> {
    loop {
        if b.over() {
            return Err(Error::Eof);
        }
        if o.v.len() > o.top {
            o.full()?;
        }
        let out = &mut o.v;
        let s = lit.read(b)? as usize;
        if s < 256 {
            out.push(s as u8);
            continue;
        }
        if s == 256 {
            return Ok(());
        }
        let i = s - 257;
        if i >= 29 {
            return Err(Error::Corrupt);
        }
        let len = LEN_BASE[i] as usize + b.get(LEN_EXTRA[i] as u32) as usize;
        let ds = dist.read(b)? as usize;
        if ds >= 30 {
            return Err(Error::Corrupt);
        }
        let d = DIST_BASE[ds] as usize + b.get(DIST_EXTRA[ds] as u32) as usize;
        let start = out.len().checked_sub(d).ok_or(Error::Corrupt)?;
        if d >= len {
            out.extend_from_within(start..start + len);
        } else {
            for k in 0..len {
                out.push(out[start + k]);
            }
        }
    }
}

/// Il flusso deflate dentro un involucro zlib, letta l'intestazione.
fn body(data: &[u8]) -> Result<&[u8]> {
    if data.len() < 6 || data[0] & 15 != 8 || !(data[0] as u16 * 256 + data[1] as u16).is_multiple_of(31) {
        return Err(Error::Format);
    }
    if data[1] & 0x20 != 0 {
        return Err(Error::Unsupported); // dizionario preimpostato
    }
    Ok(&data[2..])
}

/// L'Adler-32 dopo `n` byte di flusso è `sum`?
fn sealed(body: &[u8], n: usize, sum: u32) -> Result<()> {
    let a = body.get(n..n + 4).ok_or(Error::Eof)?;
    if u32::from_be_bytes([a[0], a[1], a[2], a[3]]) == sum { Ok(()) } else { Err(Error::Corrupt) }
}

/// Decomprime un flusso zlib (al più `max` byte) verificando l'Adler-32.
pub fn decompress(data: &[u8], max: usize) -> Result<Vec<u8>> {
    let d = body(data)?;
    let mut out = Vec::with_capacity(max.min(data.len().saturating_mul(4)));
    let n = inflate_after(&mut out, d, max)?;
    sealed(d, n, adler32(1, &out))?;
    Ok(out)
}

/// Come `decompress`, ma i byte passano a `to` un pezzo per volta: in memoria restano solo gli ultimi.
pub fn decompress_to(data: &[u8], max: usize, to: &mut dyn FnMut(&[u8]) -> Result<()>) -> Result<()> {
    let d = body(data)?;
    let mut sum = 1;
    let mut to = |b: &[u8]| {
        sum = adler32(sum, b);
        to(b)
    };
    let top = max.min(4 * BACK);
    let mut o = Flow { v: Vec::with_capacity(top + 64 + 65536), top, left: max - top, sent: 0, to: Some(&mut to) };
    let n = run(d, &mut o)?;
    o.give()?;
    drop(o);
    sealed(d, n, sum)
}

// ---------------------------------------------------------------- bit writer

struct Out {
    v: Vec<u8>,
    buf: u64,
    n: u32,
}

impl Out {
    #[inline]
    fn put(&mut self, bits: u32, n: u32) {
        self.buf |= (bits as u64) << self.n;
        self.n += n;
        while self.n >= 8 {
            self.v.push(self.buf as u8);
            self.buf >>= 8;
            self.n -= 8;
        }
    }
    fn flush(&mut self) {
        if self.n > 0 {
            self.put(0, 8 - self.n);
        }
    }
}

// ---------------------------------------------------------------- huffman build

/// Lunghezze di codice Huffman ottimali limitate a `limit` bit.
fn code_lengths(freq: &[u32], limit: u32) -> Vec<u8> {
    let mut lens = vec![0u8; freq.len()];
    let mut f: Vec<u32> = freq.to_vec();
    loop {
        let mut syms: Vec<usize> = (0..f.len()).filter(|&i| f[i] > 0).collect();
        match syms.len() {
            0 => return lens,
            1 => {
                lens[syms[0]] = 1;
                return lens;
            }
            _ => {}
        }
        syms.sort_by_key(|&i| f[i]);
        let m = syms.len();
        // metodo a due code: foglie ordinate, nodi interni creati in ordine crescente
        let mut w: Vec<u64> = syms.iter().map(|&i| f[i] as u64).collect();
        let mut parent = vec![0usize; 2 * m - 1];
        let (mut li, mut ii) = (0, m);
        for next in m..2 * m - 1 {
            let mut pick = || {
                
                if li < m && (ii >= next || w[li] <= w[ii]) { li += 1; li - 1 } else { ii += 1; ii - 1 }
            };
            let (a, b) = (pick(), pick());
            w.push(w[a] + w[b]);
            parent[a] = next;
            parent[b] = next;
        }
        let mut depth = vec![0u32; 2 * m - 1];
        for i in (0..2 * m - 2).rev() {
            depth[i] = depth[parent[i]] + 1;
        }
        if depth[..m].iter().all(|&d| d <= limit) {
            for (k, &s) in syms.iter().enumerate() {
                lens[s] = depth[k] as u8;
            }
            return lens;
        }
        for x in f.iter_mut().filter(|x| **x > 0) {
            *x = (*x >> 1) | 1;
        }
    }
}

/// Codici canonici già invertiti per la scrittura LSB-first.
fn codes(lens: &[u8]) -> Vec<u16> {
    let mut count = [0u16; 16];
    for &l in lens {
        count[l as usize] += 1;
    }
    count[0] = 0;
    let mut next = [0u16; 16];
    for l in 1..16 {
        next[l] = (next[l - 1] + count[l - 1]) << 1;
    }
    lens.iter()
        .map(|&l| {
            if l == 0 {
                return 0;
            }
            let c = next[l as usize];
            next[l as usize] += 1;
            c.reverse_bits() >> (16 - l)
        })
        .collect()
}

// ---------------------------------------------------------------- deflate

const MATCH: u32 = 1 << 31;

#[inline]
fn len_code(l: usize) -> usize {
    if l == 258 {
        return 28;
    }
    let v = l - 3;
    if v < 8 {
        return v;
    }
    let k = 31 - (v as u32).leading_zeros() as usize;
    (k - 1) * 4 + ((v >> (k - 2)) & 3)
}

#[inline]
fn dist_code(d: usize) -> usize {
    let v = d - 1;
    if v < 4 {
        return v;
    }
    let k = 31 - (v as u32).leading_zeros() as usize;
    k * 2 + ((v >> (k - 1)) & 1)
}

/// LZ77 su tutto l'input: token = letterale (byte) o MATCH|dist<<9|len.
fn lz77(d: &[u8], level: u8, filtered: bool) -> Vec<u32> {
    let min = if filtered { 6 } else { 3 };
    let (chain, nice, lazy) = match level {
        1 => (4, 16, false),
        2 => (8, 32, false),
        3 => (16, 32, false),
        4 => (16, 64, true),
        5 => (32, 128, true),
        6 => (128, 128, true),
        7 => (256, 258, true),
        8 => (1024, 258, true),
        _ => (4096, 258, true),
    };
    const HB: u32 = 15;
    const W: usize = 1 << 15;
    let mut head = vec![u32::MAX; 1 << HB];
    let mut prev = vec![u32::MAX; W];
    let hash = |i: usize| {
        ((d[i] as u32) << 16 | (d[i + 1] as u32) << 8 | d[i + 2] as u32).wrapping_mul(0x9E37_79B1)
            >> (32 - HB)
    };
    let ins = |i: usize, head: &mut Vec<u32>, prev: &mut Vec<u32>| {
        if i + 2 < d.len() {
            let h = hash(i) as usize;
            prev[i & (W - 1)] = head[h];
            head[h] = i as u32;
        }
    };
    let find = |i: usize, head: &Vec<u32>, prev: &Vec<u32>| -> (usize, usize) {
        if i + 2 >= d.len() {
            return (0, 0);
        }
        let max = (d.len() - i).min(258);
        let (mut bl, mut bd) = (2, 0);
        let mut c = head[hash(i) as usize];
        let mut n = chain;
        while c != u32::MAX && n > 0 {
            let j = c as usize;
            if i - j > W - 262 {
                break;
            }
            if d[j + bl] == d[i + bl] {
                let l = d[j..j + max].iter().zip(&d[i..i + max]).take_while(|(a, b)| a == b).count();
                if l > bl {
                    bl = l;
                    bd = i - j;
                    if l >= nice || l == max {
                        break;
                    }
                }
            }
            let p = prev[j & (W - 1)];
            if p == u32::MAX || p as usize >= j {
                break;
            }
            c = p;
            n -= 1;
        }
        // come zlib: un match di 3 troppo lontano costa più dei letterali
        if bl >= min && (bl > 3 || bd <= 4096) { (bl, bd) } else { (0, 0) }
    };
    let mut t = Vec::with_capacity(d.len() / 2);
    let mut i = 0;
    while i < d.len() {
        let (mut l, mut dist) = find(i, &head, &prev);
        ins(i, &mut head, &mut prev);
        if l > 0 && lazy && l < nice {
            let (l2, d2) = find(i + 1, &head, &prev);
            if l2 > l {
                t.push(d[i] as u32);
                i += 1;
                ins(i, &mut head, &mut prev);
                l = l2;
                dist = d2;
            }
        }
        if l == 0 {
            t.push(d[i] as u32);
            i += 1;
            continue;
        }
        t.push(MATCH | (dist as u32) << 9 | l as u32);
        for k in i + 1..i + l {
            ins(k, &mut head, &mut prev);
        }
        i += l;
    }
    t
}

/// Comprime in deflate grezzo. `level` 0 = solo stored, 1..9 come zlib.
/// `filtered` (dati già filtrati, es. righe PNG): solo match lunghi, come Z_FILTERED.
pub fn deflate(d: &[u8], level: u8, filtered: bool) -> Vec<u8> {
    let mut o = Out { v: Vec::with_capacity(d.len() / 2 + 64), buf: 0, n: 0 };
    if level == 0 || d.is_empty() {
        stored(&mut o, d, true);
        return o.v;
    }
    // A tratti di 1 MB: i segni di LZ77 occupano 2 byte per byte, e un'immagine grande non sta due volte in memoria.
    const BLOCK: usize = 1 << 15;
    let mut tratti = d.chunks(1 << 20).peekable();
    while let Some(d) = tratti.next() {
        let toks = lz77(d, level, filtered);
        let (mut pos, mut k) = (0usize, 0usize);
        while k < toks.len() {
            let end = (k + BLOCK).min(toks.len());
            let blk = &toks[k..end];
            let raw: usize = blk.iter().map(|&t| if t & MATCH != 0 { (t & 511) as usize } else { 1 }).sum();
            write_block(&mut o, blk, &d[pos..pos + raw], tratti.peek().is_none() && end == toks.len());
            pos += raw;
            k = end;
        }
    }
    o.flush();
    o.v
}

fn stored(o: &mut Out, d: &[u8], last: bool) {
    let mut ch = d.chunks(65535).peekable();
    if d.is_empty() {
        o.put(last as u32, 3);
        o.flush();
        o.v.extend_from_slice(&[0, 0, 0xFF, 0xFF]);
        return;
    }
    while let Some(c) = ch.next() {
        o.put((last && ch.peek().is_none()) as u32, 3);
        o.flush();
        let n = c.len() as u16;
        o.v.extend_from_slice(&n.to_le_bytes());
        o.v.extend_from_slice(&(!n).to_le_bytes());
        o.v.extend_from_slice(c);
    }
}

fn write_block(o: &mut Out, toks: &[u32], raw: &[u8], last: bool) {
    let mut lf = [0u32; 286];
    let mut df = [0u32; 30];
    let mut extra = 0u64;
    for &t in toks {
        if t & MATCH != 0 {
            let (l, d) = ((t & 511) as usize, ((t >> 9) & 0xFFFF) as usize);
            let (lc, dc) = (len_code(l), dist_code(d));
            lf[257 + lc] += 1;
            df[dc] += 1;
            extra += (LEN_EXTRA[lc] + DIST_EXTRA[dc]) as u64;
        } else {
            lf[t as usize] += 1;
        }
    }
    lf[256] = 1;
    let ll = code_lengths(&lf, 15);
    let mut dl = code_lengths(&df, 15);
    if dl.iter().all(|&x| x == 0) {
        dl[0] = 1;
    }
    let nl = 257.max(ll.iter().rposition(|&x| x != 0).unwrap_or(0) + 1);
    let nd = 1.max(dl.iter().rposition(|&x| x != 0).unwrap_or(0) + 1);
    // RLE delle lunghezze con i simboli 16/17/18
    let mut all = Vec::with_capacity(nl + nd);
    all.extend_from_slice(&ll[..nl]);
    all.extend_from_slice(&dl[..nd]);
    let mut rle: Vec<(u8, u8)> = Vec::new();
    let mut i = 0;
    while i < all.len() {
        let v = all[i];
        let run = all[i..].iter().take_while(|&&x| x == v).count();
        if v == 0 && run >= 3 {
            let r = run.min(138);
            rle.push(if r <= 10 { (17, r as u8 - 3) } else { (18, r as u8 - 11) });
            i += r;
        } else if v != 0 && run >= 4 {
            rle.push((v, 0));
            let r = (run - 1).min(6);
            rle.push((16, r as u8 - 3));
            i += 1 + r;
        } else {
            rle.push((v, 0));
            i += 1;
        }
    }
    let mut cf = [0u32; 19];
    for &(s, _) in &rle {
        cf[s as usize] += 1;
    }
    let cl = code_lengths(&cf, 7);
    let ncl = 4.max(CL_ORDER.iter().rposition(|&i| cl[i] != 0).unwrap_or(0) + 1);
    let cost = |lens_l: &[u8], lens_d: &[u8]| -> u64 {
        lf.iter().zip(lens_l).map(|(&f, &l)| f as u64 * l as u64).sum::<u64>()
            + df.iter().zip(lens_d).map(|(&f, &l)| f as u64 * l as u64).sum::<u64>()
            + extra
    };
    let xb = |s: u8| match s { 16 => 2, 17 => 3, 18 => 7, _ => 0 };
    let dyn_cost = 17
        + 3 * ncl as u64
        + rle.iter().map(|&(s, _)| cl[s as usize] as u64 + xb(s)).sum::<u64>()
        + cost(&ll, &dl);
    let (fl, fd) = fixed_lens();
    let fix_cost = 3 + cost(&fl[..286], &fd);
    let stored_cost = (raw.len() as u64 + 5 * (raw.len() as u64 / 65535 + 1)) * 8 + 7;
    if stored_cost <= dyn_cost.min(fix_cost) {
        return stored(o, raw, last);
    }
    o.put(last as u32, 1);
    let (ll, dl) = if fix_cost <= dyn_cost {
        o.put(1, 2);
        (fl.to_vec(), fd.to_vec())
    } else {
        o.put(2, 2);
        o.put((nl - 257) as u32, 5);
        o.put((nd - 1) as u32, 5);
        o.put((ncl - 4) as u32, 4);
        for &i in &CL_ORDER[..ncl] {
            o.put(cl[i] as u32, 3);
        }
        let cc = codes(&cl);
        for &(s, e) in &rle {
            o.put(cc[s as usize] as u32, cl[s as usize] as u32);
            o.put(e as u32, xb(s) as u32);
        }
        (ll, dl)
    };
    let (lc, dc) = (codes(&ll), codes(&dl));
    for &t in toks {
        if t & MATCH != 0 {
            let (l, d) = ((t & 511) as usize, ((t >> 9) & 0xFFFF) as usize);
            let (a, b) = (len_code(l), dist_code(d));
            o.put(lc[257 + a] as u32, ll[257 + a] as u32);
            o.put((l - LEN_BASE[a] as usize) as u32, LEN_EXTRA[a] as u32);
            o.put(dc[b] as u32, dl[b] as u32);
            o.put((d - DIST_BASE[b] as usize) as u32, DIST_EXTRA[b] as u32);
        } else {
            o.put(lc[t as usize] as u32, ll[t as usize] as u32);
        }
    }
    o.put(lc[256] as u32, ll[256] as u32);
}

/// Comprime in formato zlib (header, deflate, Adler-32).
pub fn compress(d: &[u8], level: u8, filtered: bool) -> Vec<u8> {
    let lv = match level { 0..=1 => 0, 2..=5 => 1, 6 => 2, _ => 3 };
    let h = 0x7800u16 | lv << 6;
    let h = h + 31 - h % 31;
    let mut v = h.to_be_bytes().to_vec();
    v.extend_from_slice(&deflate(d, level, filtered));
    v.extend_from_slice(&adler32(1, d).to_be_bytes());
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(n: usize) -> Vec<u8> {
        let mut s = 12345u32;
        (0..n)
            .map(|i| {
                s = s.wrapping_mul(1103515245).wrapping_add(12345);
                if i % 300 < 150 { (i / 7 % 13) as u8 + b'a' } else { (s >> 24) as u8 }
            })
            .collect()
    }

    #[test]
    fn checksums() {
        assert_eq!(crc32(0, b"123456789"), 0xCBF4_3926);
        let v = sample(70_001);
        for i in [0, 1, 4096, 70_000, 70_001] {
            assert_eq!(crc32_join(crc32(0, &v[..i]), crc32(0, &v[i..]), (v.len() - i) as u64), crc32(0, &v));
        }
        assert_eq!(adler32(1, b"Wikipedia"), 0x11E6_0398);
    }

    #[test]
    fn code_tables() {
        for l in 3..=258 {
            let c = len_code(l);
            assert!(l >= LEN_BASE[c] as usize && l < LEN_BASE[c] as usize + (1 << LEN_EXTRA[c]) || l == 258);
        }
        for d in 1..=32768 {
            let c = dist_code(d);
            assert!(d >= DIST_BASE[c] as usize && d < DIST_BASE[c] as usize + (1 << DIST_EXTRA[c]));
        }
    }

    #[test]
    fn roundtrip_levels() {
        for n in [0, 1, 2, 3, 100, 70000, 200_000] {
            let d = sample(n);
            for lv in [0, 1, 4, 6, 9] {
                let c = compress(&d, lv, lv % 2 == 0);
                assert_eq!(decompress(&c, usize::MAX).unwrap(), d, "n={n} lv={lv}");
            }
        }
        let z = vec![0u8; 100_000];
        let c = compress(&z, 6, false);
        assert!(c.len() < 300);
        assert_eq!(decompress(&c, usize::MAX).unwrap(), z);
    }

    #[test]
    fn compresses_text() {
        let t: Vec<u8> = b"the quick brown fox jumps over the lazy dog. ".repeat(500);
        let c = compress(&t, 9, false);
        assert!(c.len() < 200, "{}", c.len());
    }

    #[test]
    fn zlib_reference() {
        // python3: zlib.compress(b"hello hello hello hello", 9)
        let z = [
            0x78, 0xda, 0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0x57, 0xc8, 0x40, 0x27, 0x01, 0x68, 0x03, 0x08,
            0xb1,
        ];
        assert_eq!(decompress(&z, usize::MAX).unwrap(), b"hello hello hello hello");
    }

    #[test]
    fn corrupt_is_error() {
        let d = sample(5000);
        let mut c = compress(&d, 6, false);
        assert!(decompress(&c[..c.len() / 2], usize::MAX).is_err());
        let n = c.len();
        c[n / 2] ^= 0x55;
        assert!(decompress(&c, usize::MAX).is_err());
    }
}
