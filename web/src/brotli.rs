//! Decompressione Brotli (RFC 7932): meta-blocchi, codici prefisso semplici e complessi, cambi di
//! blocco, modelli di contesto, distanze con NPOSTFIX/NDIRECT, dizionario statico e 121 trasformate.
//! Algoritmo e tabelle portati dal decodificatore di riferimento google/brotli (licenza MIT,
//! © Google Inc.); `brotli_dict.bin` è il dizionario dell'RFC (SHA-256 20e42eb1…5c70).
//! L'uscita intera fa da finestra scorrevole: niente buffer circolare a parte.

use alloc::vec;
use alloc::vec::Vec;

type R<T> = Result<T, &'static str>;

static DICT: &[u8; 122784] = include_bytes!("brotli_dict.bin");

const TRUNC: &str = "brotli: dati troncati";
const BAD: &str = "brotli: flusso non valido";

/// Lettore di bit LSB-first con accumulatore a 64 bit; oltre la fine legge zeri (controllo a parte).
struct Bits<'a> {
    d: &'a [u8],
    pos: usize,
    v: u64,
    n: u32,
}

impl<'a> Bits<'a> {
    #[inline]
    fn fill(&mut self) {
        if let Some(w) = self.d.get(self.pos..self.pos + 8) {
            // I bit oltre `n + 8k` sono quelli del byte successivo: rileggerli non cambia nulla.
            let k = (63 - self.n) >> 3;
            self.v |= u64::from_le_bytes(w.try_into().unwrap()) << self.n;
            self.pos += k as usize;
            self.n += k << 3;
        } else {
            while self.n <= 56 {
                self.v |= (*self.d.get(self.pos).unwrap_or(&0) as u64) << self.n;
                self.pos += 1;
                self.n += 8;
            }
        }
    }

    /// Legge `k` ≤ 32 bit.
    #[inline]
    fn read(&mut self, k: u32) -> u32 {
        if self.n < k {
            self.fill();
        }
        let x = (self.v & ((1u64 << k) - 1)) as u32;
        self.v >>= k;
        self.n -= k;
        x
    }

    /// Simbolo da una tabella di [`build`].
    #[inline]
    fn sym(&mut self, t: &[u32]) -> usize {
        if self.n < 15 {
            self.fill();
        }
        let mut e = t[(self.v & 0xff) as usize];
        if e >> 16 >= 16 {
            let sub = (e >> 16) - 16;
            self.v >>= 8;
            self.n -= 8;
            e = t[(e & 0xffff) as usize + (self.v & ((1 << sub) - 1)) as usize];
        }
        self.v >>= e >> 16;
        self.n -= e >> 16;
        (e & 0xffff) as usize
    }

    /// `true` se si è letto oltre la fine dei dati.
    fn over(&self) -> bool {
        self.pos * 8 > self.d.len() * 8 + self.n as usize
    }

    /// Allinea al byte (bit di riempimento a zero) e dà la posizione in byte.
    fn align(&mut self) -> R<usize> {
        if self.read(self.n & 7) != 0 {
            return Err(BAD);
        }
        let p = self.pos - (self.n >> 3) as usize;
        if p > self.d.len() {
            return Err(TRUNC);
        }
        Ok(p)
    }

    fn seek(&mut self, p: usize) {
        (self.pos, self.v, self.n) = (p, 0, 0);
    }
}

/// Accoda a `t` la tabella del codice canonico di lunghezze `lens` (bit invertiti, come nel flusso):
/// radice di 8 bit più sottotabelle. Voce = lunghezza << 16 | simbolo; rimando = (16 + bit) << 16 | posizione.
fn build(t: &mut Vec<u32>, lens: &[u8]) -> R<()> {
    let base = t.len();
    let mut count = [0u16; 16];
    for &l in lens {
        count[l as usize] += 1;
    }
    let used = lens.len() - count[0] as usize;
    if used <= 1 {
        // Un solo simbolo: codice di zero bit.
        let s = lens.iter().position(|&l| l != 0).ok_or(BAD)?;
        t.resize(base + 256, s as u32);
        return Ok(());
    }
    let (mut left, mut code, mut next) = (1i32, 0u32, [0u32; 16]);
    for l in 1..16 {
        left = (left << 1) - count[l] as i32;
        if left < 0 {
            return Err(BAD);
        }
        code = (code + count[l - 1] as u32 * (l > 1) as u32) << 1;
        next[l] = code;
    }
    if left != 0 {
        return Err(BAD);
    }
    let mut rev = [0u16; 704];
    let mut sub = [0u8; 256];
    for (s, &l) in lens.iter().enumerate().filter(|(_, &l)| l != 0) {
        let c = next[l as usize];
        next[l as usize] += 1;
        let r = (c.reverse_bits() >> (32 - l as u32)) as u16;
        rev[s] = r;
        if l > 8 {
            let p = (r & 0xff) as usize;
            sub[p] = sub[p].max(l - 8);
        }
    }
    t.resize(base + 256, 0);
    for (p, &b) in sub.iter().enumerate().filter(|(_, &b)| b != 0) {
        t[base + p] = (16 + b as u32) << 16 | (t.len() - base) as u32;
        t.resize(t.len() + (1 << b), 0);
    }
    for (s, &l) in lens.iter().enumerate().filter(|(_, &l)| l != 0) {
        let r = rev[s] as usize;
        if l <= 8 {
            for i in (r..256).step_by(1 << l) {
                t[base + i] = (l as u32) << 16 | s as u32;
            }
        } else {
            let e = t[base + (r & 0xff)];
            let (off, b) = (base + (e & 0xffff) as usize, (e >> 16) - 16);
            for i in ((r >> 8)..1 << b).step_by(1 << (l - 8)) {
                t[off + i] = (l as u32 - 8) << 16 | s as u32;
            }
        }
    }
    Ok(())
}

/// Codice prefisso (RFC 7932 §3.4–3.5) per un alfabeto di `size` ≤ 704 simboli, accodato a `t`.
fn read_code(b: &mut Bits, size: usize, t: &mut Vec<u32>) -> R<()> {
    let mut lens = [0u8; 704];
    let lens = &mut lens[..size];
    let hskip = b.read(2);
    if hskip == 1 {
        // Codice semplice: da 1 a 4 simboli elencati.
        let bits = 32 - (size as u32 - 1).leading_zeros();
        let n = b.read(2) as usize + 1;
        let mut s = [0usize; 4];
        for i in 0..n {
            s[i] = b.read(bits) as usize;
            if s[i] >= size || s[..i].contains(&s[i]) {
                return Err(BAD);
            }
        }
        let l: &[u8] = match n {
            1 => &[1],
            2 => &[1, 1],
            3 => &[1, 2, 2],
            _ if b.read(1) == 1 => &[1, 2, 3, 3],
            _ => &[2, 2, 2, 2],
        };
        for i in 0..n {
            lens[s[i]] = l[i];
        }
        return build(t, lens);
    }
    // Codice complesso: prima le lunghezze del codice delle lunghezze, con un codice fisso.
    const ORDER: [usize; 18] = [1, 2, 3, 4, 0, 5, 17, 6, 16, 7, 8, 9, 10, 11, 12, 13, 14, 15];
    const FIX_LEN: [u8; 16] = [2, 2, 2, 3, 2, 2, 2, 4, 2, 2, 2, 3, 2, 2, 2, 4];
    const FIX_VAL: [u8; 16] = [0, 4, 3, 2, 0, 4, 3, 1, 0, 4, 3, 2, 0, 4, 3, 5];
    let mut cl = [0u8; 18];
    let (mut space, mut num) = (32i32, 0);
    for &o in &ORDER[hskip as usize..] {
        if b.n < 4 {
            b.fill();
        }
        let i = (b.v & 15) as usize;
        b.read(FIX_LEN[i] as u32);
        let v = FIX_VAL[i];
        cl[o] = v;
        if v != 0 {
            space -= 32 >> v;
            num += 1;
            if space <= 0 {
                break;
            }
        }
    }
    if !(num == 1 || space == 0) {
        return Err(BAD);
    }
    let mut ct = Vec::with_capacity(256);
    build(&mut ct, &cl)?;
    let (mut s, mut prev, mut rep, mut rep_len, mut space) = (0usize, 8u8, 0usize, 0u8, 32768i32);
    while s < size && space > 0 {
        let c = b.sym(&ct) as u8;
        if c < 16 {
            lens[s] = c;
            s += 1;
            rep = 0;
            if c != 0 {
                prev = c;
                space -= 32768 >> c;
            }
        } else {
            let (extra, len) = if c == 16 { (2, prev) } else { (3, 0) };
            if rep_len != len {
                rep = 0;
                rep_len = len;
            }
            let old = rep;
            if rep > 0 {
                rep = (rep - 2) << extra;
            }
            rep += b.read(extra) as usize + 3;
            let delta = rep - old;
            if s + delta > size {
                return Err(BAD);
            }
            lens[s..s + delta].fill(rep_len);
            s += delta;
            if rep_len != 0 {
                space -= (delta as i32) * (32768 >> rep_len);
            }
        }
        if b.over() {
            return Err(TRUNC);
        }
    }
    if space != 0 {
        return Err(BAD);
    }
    build(t, lens)
}

/// Intero 1..=256 (NBLTYPES, NTREES).
fn var256(b: &mut Bits) -> u32 {
    if b.read(1) == 0 {
        return 1;
    }
    match b.read(3) {
        0 => 2,
        n => b.read(n) + (1 << n) + 1,
    }
}

#[rustfmt::skip]
const BL_BASE: [u32; 26] =
    [1, 5, 9, 13, 17, 25, 33, 41, 49, 65, 81, 97, 113, 145, 177, 209, 241, 305, 369, 497, 753, 1265, 2289, 4337, 8433, 16625];
const BL_BITS: [u8; 26] = [2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 6, 6, 7, 8, 9, 10, 11, 12, 13, 24];

/// Stato dei blocchi di una categoria (letterali, comandi, distanze).
struct Blocks {
    n: u32,
    types: Vec<u32>,
    counts: Vec<u32>,
    cur: u32,
    prev: u32,
    left: u32,
}

impl Blocks {
    fn read(b: &mut Bits) -> R<Self> {
        let n = var256(b);
        let mut k = Blocks { n, types: Vec::new(), counts: Vec::new(), cur: 0, prev: 1, left: 1 << 28 };
        if n >= 2 {
            read_code(b, n as usize + 2, &mut k.types)?;
            read_code(b, 26, &mut k.counts)?;
            k.left = k.count(b);
        }
        Ok(k)
    }

    fn count(&self, b: &mut Bits) -> u32 {
        let s = b.sym(&self.counts);
        BL_BASE[s] + b.read(BL_BITS[s] as u32)
    }

    /// Consuma un elemento, passando al blocco successivo se quello corrente è finito.
    #[inline]
    fn step(&mut self, b: &mut Bits) {
        if self.left == 0 {
            let mut t = match b.sym(&self.types) as u32 {
                0 => self.prev,
                1 => self.cur + 1,
                c => c - 2,
            };
            if t >= self.n {
                t -= self.n;
            }
            (self.prev, self.cur) = (self.cur, t);
            self.left = self.count(b);
        }
        self.left -= 1;
    }
}

/// Mappa di contesto (§7.3): `size` voci, alberi da 0 a `ntrees - 1`.
fn context_map(b: &mut Bits, size: usize, ntrees: u32) -> R<Vec<u8>> {
    let mut m = vec![0u8; size];
    if ntrees < 2 {
        return Ok(m);
    }
    let rle = if b.read(1) == 1 { b.read(4) + 1 } else { 0 };
    let mut t = Vec::new();
    read_code(b, (ntrees + rle) as usize, &mut t)?;
    let mut i = 0;
    while i < size {
        match b.sym(&t) as u32 {
            0 => i += 1,
            c if c <= rle => {
                i += (1 << c) + b.read(c) as usize;
                if i > size {
                    return Err(BAD);
                }
            }
            c => {
                m[i] = (c - rle) as u8;
                i += 1;
            }
        }
    }
    if b.read(1) == 1 {
        // Move-to-front inverso.
        let mut mtf: [u8; 256] = core::array::from_fn(|i| i as u8);
        for v in m.iter_mut() {
            let i = *v as usize;
            *v = mtf[i];
            mtf.copy_within(0..i, 1);
            mtf[0] = *v;
        }
    }
    Ok(m)
}

/// Gruppo di alberi Huffman in un'unica tabella.
struct Group {
    t: Vec<u32>,
    off: Vec<usize>,
}

impl Group {
    fn read(b: &mut Bits, n: u32, size: usize) -> R<Self> {
        let mut g = Group { t: Vec::new(), off: Vec::with_capacity(n as usize) };
        for _ in 0..n {
            g.off.push(g.t.len());
            read_code(b, size, &mut g.t)?;
        }
        Ok(g)
    }

    #[inline]
    fn get(&self, i: usize) -> &[u32] {
        &self.t[self.off[i]..]
    }
}

const INS_BASE: [u32; 24] =
    [0, 1, 2, 3, 4, 5, 6, 8, 10, 14, 18, 26, 34, 50, 66, 98, 130, 194, 322, 578, 1090, 2114, 6210, 22594];
const INS_BITS: [u8; 24] = [0, 0, 0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 7, 8, 9, 10, 12, 14, 24];
const COPY_BASE: [u32; 24] =
    [2, 3, 4, 5, 6, 7, 8, 9, 10, 12, 14, 18, 22, 30, 38, 54, 70, 102, 134, 198, 326, 582, 1094, 2118];
const COPY_BITS: [u8; 24] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 7, 8, 9, 10, 24];
/// Primo codice di inserimento e di copia per ciascuna delle 11 celle di 64 comandi.
const CELL_INS: [u8; 11] = [0, 0, 0, 0, 8, 8, 0, 16, 8, 16, 16];
const CELL_COPY: [u8; 11] = [0, 8, 0, 8, 0, 8, 16, 0, 16, 8, 16];
/// Codici di distanza 0..16: quale distanza recente e con che scarto.
const D_IDX: [u8; 16] = [0, 1, 2, 3, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1, 1];
const D_DELTA: [i8; 16] = [0, 0, 0, 0, -1, 1, -2, 2, -3, 3, -1, 1, -2, 2, -3, 3];

/// Contesto UTF8 dell'ultimo byte nell'intervallo ASCII (RFC 7932 §7.1, Lut0).
#[rustfmt::skip]
const UTF8_ASCII: [u8; 128] = [
     0,  0,  0,  0,  0,  0,  0,  0,  0,  4,  4,  0,  0,  4,  0,  0,
     0,  0,  0,  0,  0,  0,  0,  0,  0,  0,  0,  0,  0,  0,  0,  0,
     8, 12, 16, 12, 12, 20, 12, 16, 24, 28, 12, 12, 32, 12, 36, 12,
    44, 44, 44, 44, 44, 44, 44, 44, 44, 44, 32, 32, 24, 40, 28, 12,
    12, 48, 52, 52, 52, 48, 52, 52, 52, 48, 52, 52, 52, 52, 52, 48,
    52, 52, 52, 52, 52, 48, 52, 52, 52, 52, 52, 24, 12, 28, 12, 12,
    12, 56, 60, 60, 60, 56, 60, 60, 60, 56, 60, 60, 60, 60, 60, 56,
    60, 60, 60, 60, 60, 56, 60, 60, 60, 60, 60, 24, 12, 28, 12,  0,
];

/// Classe del penultimo byte in modo UTF8 (Lut1).
fn utf8_prev(p: u8) -> u8 {
    match p {
        b'!'..=b'/' | b':'..=b'@' | b'['..=b'`' | b'{'..=b'~' => 1,
        b'0'..=b'9' | b'A'..=b'Z' => 2,
        b'a'..=b'z' => 3,
        0xe0.. => 2,
        _ => 0,
    }
}

/// Classe con segno (Lut2).
fn signed(p: u8) -> u8 {
    match p {
        0 => 0,
        1..=15 => 1,
        16..=63 => 2,
        64..=127 => 3,
        128..=191 => 4,
        192..=239 => 5,
        240..=254 => 6,
        255 => 7,
    }
}

/// Contesto del letterale (0..64) secondo il modo del tipo di blocco.
#[inline]
fn context(mode: u8, p1: u8, p2: u8) -> usize {
    (match mode {
        0 => p1 & 63,
        1 => p1 >> 2,
        2 => (if p1 < 128 { UTF8_ASCII[p1 as usize] } else { (p1 >= 0xc0) as u8 * 2 | p1 & 1 }) | utf8_prev(p2),
        _ => signed(p1) << 3 | signed(p2),
    }) as usize
}

/// Bit dell'indice delle parole del dizionario per lunghezza (4..=24).
const NDBITS: [u8; 25] = [0, 0, 0, 0, 10, 10, 11, 11, 10, 10, 10, 10, 10, 9, 9, 8, 7, 7, 8, 7, 7, 6, 6, 5, 5];
const fn dict_offsets() -> [u32; 26] {
    let mut o = [0u32; 26];
    let mut l = 4;
    while l < 25 {
        o[l + 1] = o[l] + ((l as u32) << NDBITS[l]);
        l += 1;
    }
    o
}
const DOFF: [u32; 26] = dict_offsets();
const _: () = assert!(DOFF[25] == 122784);

/// Prefissi e suffissi delle trasformate (RFC 7932 appendice B).
#[rustfmt::skip]
const AFFIX: [&[u8]; 50] = [
    b" ", b", ", b" of the ", b" of ", b"s ", b".", b" and ", b" in ", b"\"", b" to ", b"\">", b"\n", b". ", b"]",
    b" for ", b" a ", b" that ", b"'", b" with ", b" from ", b" by ", b"(", b". The ", b" on ", b" as ", b" is ",
    b"ing ", b"\n\t", b":", b"ed ", b"=\"", b" at ", b"ly ", b",", b"='", b".com/", b". This ", b" not ", b"er ",
    b"al ", b"ful ", b"ive ", b"less ", b"est ", b"ize ", b"\xc2\xa0", b"ous ", b" the ", b"e ", b"",
];
/// Terne (prefisso, tipo, suffisso). Tipo: 0 identità, 1..=9 togli ultimi n, 10 maiuscola iniziale,
/// 11 tutto maiuscolo, 12..=20 togli primi n - 11.
#[rustfmt::skip]
const TRANSFORMS: [u8; 363] = [
    49, 0, 49,  49, 0, 0,  0, 0, 0,  49, 12, 49,  49, 10, 0,  49, 0, 47,  0, 0, 49,  4, 0, 0,  49, 0, 3,  49, 10, 49,
    49, 0, 6,  49, 13, 49,  49, 1, 49,  1, 0, 0,  49, 0, 1,  0, 10, 0,  49, 0, 7,  49, 0, 9,  48, 0, 0,  49, 0, 8,
    49, 0, 5,  49, 0, 10,  49, 0, 11,  49, 3, 49,  49, 0, 13,  49, 0, 14,  49, 14, 49,  49, 2, 49,  49, 0, 15,  49, 0, 16,
    0, 10, 49,  49, 0, 12,  5, 0, 49,  0, 0, 1,  49, 15, 49,  49, 0, 18,  49, 0, 17,  49, 0, 19,  49, 0, 20,  49, 16, 49,
    49, 17, 49,  47, 0, 49,  49, 4, 49,  49, 0, 22,  49, 11, 49,  49, 0, 23,  49, 0, 24,  49, 0, 25,  49, 7, 49,  49, 1, 26,
    49, 0, 27,  49, 0, 28,  0, 0, 12,  49, 0, 29,  49, 20, 49,  49, 18, 49,  49, 6, 49,  49, 0, 21,  49, 10, 1,  49, 8, 49,
    49, 0, 31,  49, 0, 32,  47, 0, 3,  49, 5, 49,  49, 9, 49,  0, 10, 1,  49, 10, 8,  5, 0, 21,  49, 11, 0,  49, 10, 10,
    49, 0, 30,  0, 0, 5,  35, 0, 49,  47, 0, 2,  49, 10, 17,  49, 0, 36,  49, 0, 33,  5, 0, 0,  49, 10, 21,  49, 10, 5,
    49, 0, 37,  0, 0, 30,  49, 0, 38,  0, 11, 0,  49, 0, 39,  0, 11, 49,  49, 0, 34,  49, 11, 8,  49, 10, 12,  0, 0, 21,
    49, 0, 40,  0, 10, 12,  49, 0, 41,  49, 0, 42,  49, 11, 17,  49, 0, 43,  0, 10, 5,  49, 11, 10,  0, 0, 34,  49, 10, 33,
    49, 0, 44,  49, 11, 5,  45, 0, 49,  0, 0, 33,  49, 10, 30,  49, 11, 30,  49, 0, 46,  49, 11, 1,  49, 10, 34,  0, 10, 33,
    0, 11, 30,  0, 11, 1,  49, 11, 33,  49, 11, 21,  49, 11, 12,  0, 11, 5,  49, 11, 34,  0, 11, 12,  0, 10, 30,  0, 11, 34,
    0, 10, 34,
];

/// Maiuscola "alla brotli" del carattere UTF-8 in testa a `p`; dà quanti byte salta.
fn upper(p: &mut [u8]) -> usize {
    if p[0] < 0xc0 {
        p[0] ^= (p[0].is_ascii_lowercase() as u8) << 5;
        1
    } else if p[0] < 0xe0 {
        if let Some(c) = p.get_mut(1) {
            *c ^= 32;
        }
        2
    } else {
        if let Some(c) = p.get_mut(2) {
            *c ^= 5;
        }
        3
    }
}

/// Accoda a `out` la parola `w` del dizionario con la trasformata `i`.
fn transform(out: &mut Vec<u8>, w: &[u8], i: usize) {
    let (p, t, s) = (TRANSFORMS[3 * i] as usize, TRANSFORMS[3 * i + 1] as usize, TRANSFORMS[3 * i + 2] as usize);
    out.extend_from_slice(AFFIX[p]);
    let w = match t {
        1..=9 => &w[..w.len().saturating_sub(t)],
        12.. => &w[(t - 11).min(w.len())..],
        _ => w,
    };
    let mut i = out.len();
    out.extend_from_slice(w);
    while (t == 10 || t == 11) && i < out.len() {
        i += upper(&mut out[i..]);
        if t == 10 {
            break;
        }
    }
    out.extend_from_slice(AFFIX[s]);
}

/// Decomprime un flusso Brotli; errore se l'uscita supererebbe `limit` byte.
pub fn decompress(data: &[u8], limit: usize) -> R<Vec<u8>> {
    let mut b = Bits { d: data, pos: 0, v: 0, n: 0 };
    let wbits = if b.read(1) == 0 {
        16
    } else {
        match b.read(3) {
            0 => match b.read(3) {
                0 => 17,
                1 => return Err(BAD),
                n => 8 + n,
            },
            n => 17 + n,
        }
    };
    let max_back = (1usize << wbits) - 16;
    let mut out: Vec<u8> = Vec::new();
    let mut last = [4usize, 11, 15, 16];
    loop {
        if b.over() {
            return Err(TRUNC);
        }
        let is_last = b.read(1) == 1;
        if is_last && b.read(1) == 1 {
            break;
        }
        let nib = b.read(2);
        if nib == 3 {
            // Metadati: si saltano.
            if b.read(1) != 0 {
                return Err(BAD);
            }
            let nb = b.read(2);
            let mut len = 0usize;
            for i in 0..nb {
                let x = b.read(8) as usize;
                if i + 1 == nb && nb > 1 && x == 0 {
                    return Err(BAD);
                }
                len |= x << (8 * i);
            }
            let p = b.align()? + len + (nb > 0) as usize;
            if p > data.len() {
                return Err(TRUNC);
            }
            b.seek(p);
            if is_last {
                break;
            }
            continue;
        }
        let mut mlen = 0usize;
        for i in 0..nib + 4 {
            let x = b.read(4) as usize;
            if i + 1 == nib + 4 && nib > 0 && x == 0 {
                return Err(BAD);
            }
            mlen |= x << (4 * i);
        }
        mlen += 1;
        if out.len() + mlen > limit {
            return Err("brotli: uscita oltre il limite");
        }
        out.reserve(mlen);
        if !is_last && b.read(1) == 1 {
            // Blocco non compresso.
            let p = b.align()?;
            out.extend_from_slice(data.get(p..p + mlen).ok_or(TRUNC)?);
            b.seek(p + mlen);
            continue;
        }
        let mut bl = [Blocks::read(&mut b)?, Blocks::read(&mut b)?, Blocks::read(&mut b)?];
        let npostfix = b.read(2);
        let ndirect = b.read(4) << npostfix;
        let modes: Vec<u8> = (0..bl[0].n).map(|_| b.read(2) as u8).collect();
        let ntl = var256(&mut b);
        let cml = context_map(&mut b, 64 * bl[0].n as usize, ntl)?;
        let ntd = var256(&mut b);
        let cmd = context_map(&mut b, 4 * bl[2].n as usize, ntd)?;
        let lit = Group::read(&mut b, ntl, 256)?;
        let ins = Group::read(&mut b, bl[1].n, 704)?;
        let dist = Group::read(&mut b, ntd, 16 + ndirect as usize + (48 << npostfix))?;
        let (pmask, nd) = ((1usize << npostfix) - 1, ndirect as usize);
        let mut left = mlen;
        while left > 0 {
            if b.over() {
                return Err(TRUNC);
            }
            bl[1].step(&mut b);
            let c = b.sym(ins.get(bl[1].cur as usize));
            let (ic, cc) = ((CELL_INS[c >> 6] as usize) + ((c >> 3) & 7), (CELL_COPY[c >> 6] as usize) + (c & 7));
            let ilen = (INS_BASE[ic] + b.read(INS_BITS[ic] as u32)) as usize;
            let clen = (COPY_BASE[cc] + b.read(COPY_BITS[cc] as u32)) as usize;
            if ilen > left {
                return Err(BAD);
            }
            left -= ilen;
            let (mut p1, mut p2) = match out.len() {
                0 => (0, 0),
                1 => (out[0], 0),
                n => (out[n - 1], out[n - 2]),
            };
            for _ in 0..ilen {
                bl[0].step(&mut b);
                let t = bl[0].cur as usize;
                let tree = cml[t * 64 + context(modes[t], p1, p2)] as usize;
                (p2, p1) = (p1, b.sym(lit.get(tree)) as u8);
                out.push(p1);
            }
            if left == 0 {
                break;
            }
            let (d, dc) = if c < 128 {
                (last[0], 0)
            } else {
                bl[2].step(&mut b);
                let ctx = if clen > 4 { 3 } else { clen - 2 };
                let dc = b.sym(dist.get(cmd[bl[2].cur as usize * 4 + ctx] as usize));
                let d = if dc < 16 {
                    let d = last[D_IDX[dc] as usize] as isize + D_DELTA[dc] as isize;
                    if d <= 0 {
                        return Err(BAD);
                    }
                    d as usize
                } else if dc < 16 + nd {
                    dc - 15
                } else {
                    let x = dc - nd - 16;
                    let nbits = 1 + (x >> (npostfix + 1)) as u32;
                    let off = ((2 + ((x >> npostfix) & 1)) << nbits) - 4;
                    ((off + b.read(nbits) as usize) << npostfix) + (x & pmask) + nd + 1
                };
                (d, dc)
            };
            let maxd = max_back.min(out.len());
            if d > maxd {
                // Riferimento al dizionario statico.
                if !(4..=24).contains(&clen) {
                    return Err(BAD);
                }
                let id = d - maxd - 1;
                let nb = NDBITS[clen];
                let (w, tr) = (id & ((1 << nb) - 1), id >> nb);
                if tr >= 121 {
                    return Err(BAD);
                }
                let o = DOFF[clen] as usize + w * clen;
                let start = out.len();
                transform(&mut out, &DICT[o..o + clen], tr);
                if out.len() - start > left {
                    return Err(BAD);
                }
                left -= out.len() - start;
            } else {
                if clen > left {
                    return Err(BAD);
                }
                left -= clen;
                if dc != 0 {
                    last = [d, last[0], last[1], last[2]];
                }
                let s = out.len() - d;
                if d >= clen {
                    out.extend_from_within(s..s + clen);
                } else {
                    for i in s..s + clen {
                        out.push(out[i]);
                    }
                }
            }
        }
        if is_last {
            break;
        }
    }
    if b.over() {
        return Err(TRUNC);
    }
    Ok(out)
}
