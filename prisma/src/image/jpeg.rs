//! JPEG (JFIF, EXIF, Adobe). Decoder baseline e progressivo (Huffman), restart,
//! campionamenti qualsiasi (4:4:4, 4:2:2, 4:2:0, 4:1:1, 4:4:0, grigio), CMYK e YCCK
//! Adobe; IDCT intera a 32 bit e sovracampionamento bilineare ("fancy"). Le foto grandi si
//! possono leggere già dimezzate fino a 8 volte per lato, con IDCT più piccole.
//! Encoder baseline 4:2:0 o 4:4:4 (grigio se l'immagine lo è), tabelle standard
//! scalate per qualità 1..100, Huffman standard oppure ottimizzato.
//! Lettura EXIF: orientamento, fotocamera, data, esposizione, ISO, focale, GPS.
//! Non gestiti (Unsupported): codifica aritmetica, lossless, 12 bit, DNL.

use super::{Room, Shrink};
use crate::{Error, Image, Result};
use alloc::{string::String, vec, vec::Vec};

/// Posizione naturale (riga*8+colonna) dell'indice zigzag k.
pub(crate) const ZZ: [u8; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27,
    20, 13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58,
    59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

/// Tabelle Huffman standard (Annex K.3) come corpo DHT: DC luma, AC luma, DC croma,
/// AC croma. Il decoder le precarica (MJPEG senza DHT), l'encoder le usa di base.
const STD_DHT: [u8; 416] = [
    0x00, 0x00, 0x01, 0x05, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06,
    0x07, 0x08, 0x09, 0x0a, 0x0b, 0x10, 0x00, 0x02, 0x01, 0x03, 0x03, 0x02, 0x04, 0x03, 0x05, 0x05, 0x04, 0x04, 0x00, 0x00, 0x01, 0x7d, 0x01, 0x02,
    0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61, 0x07, 0x22, 0x71, 0x14, 0x32, 0x81, 0x91, 0xa1, 0x08, 0x23, 0x42,
    0xb1, 0xc1, 0x15, 0x52, 0xd1, 0xf0, 0x24, 0x33, 0x62, 0x72, 0x82, 0x09, 0x0a, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x25, 0x26, 0x27, 0x28, 0x29, 0x2a,
    0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63,
    0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8a, 0x92,
    0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8,
    0xb9, 0xba, 0xc2, 0xc3, 0xc4, 0xc5, 0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe1, 0xe2, 0xe3, 0xe4,
    0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea, 0xf1, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8, 0xf9, 0xfa, 0x01, 0x00, 0x03, 0x01, 0x01, 0x01, 0x01, 0x01,
    0x01, 0x01, 0x01, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x11, 0x00, 0x02,
    0x01, 0x02, 0x04, 0x04, 0x03, 0x04, 0x07, 0x05, 0x04, 0x04, 0x00, 0x01, 0x02, 0x77, 0x00, 0x01, 0x02, 0x03, 0x11, 0x04, 0x05, 0x21, 0x31, 0x06,
    0x12, 0x41, 0x51, 0x07, 0x61, 0x71, 0x13, 0x22, 0x32, 0x81, 0x08, 0x14, 0x42, 0x91, 0xa1, 0xb1, 0xc1, 0x09, 0x23, 0x33, 0x52, 0xf0, 0x15, 0x62,
    0x72, 0xd1, 0x0a, 0x16, 0x24, 0x34, 0xe1, 0x25, 0xf1, 0x17, 0x18, 0x19, 0x1a, 0x26, 0x27, 0x28, 0x29, 0x2a, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a,
    0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0x6a,
    0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x82, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98,
    0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3, 0xc4, 0xc5,
    0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea, 0xf2,
    0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8, 0xf9, 0xfa,
];

/// Tabelle di quantizzazione base (Annex K.1), ordine naturale: luma e croma.
const QBASE: [[u8; 64]; 2] = [
    [
        16, 11, 10, 16, 24, 40, 51, 61, 12, 12, 14, 19, 26, 58, 60, 55, 14, 13, 16, 24, 40, 57,
        69, 56, 14, 17, 22, 29, 51, 87, 80, 62, 18, 22, 37, 56, 68, 109, 103, 77, 24, 35, 55, 64,
        81, 104, 113, 92, 49, 64, 78, 87, 103, 121, 120, 101, 72, 92, 95, 98, 112, 100, 103, 99,
    ],
    [
        17, 18, 24, 47, 99, 99, 99, 99, 18, 21, 26, 66, 99, 99, 99, 99, 24, 26, 56, 99, 99, 99,
        99, 99, 47, 66, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
        99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
    ],
];

fn be16(d: &[u8], i: usize) -> Result<usize> {
    match d.get(i..i + 2) {
        Some(b) => Ok((b[0] as usize) << 8 | b[1] as usize),
        None => Err(Error::Eof),
    }
}

/// Scorre le tabelle di un corpo DHT: (classe<<4|id, 16 conteggi, simboli).
fn dht_each(mut s: &[u8], mut f: impl FnMut(u8, &[u8], &[u8]) -> Result<()>) -> Result<()> {
    while !s.is_empty() {
        let cnt = s.get(1..17).ok_or(Error::Eof)?;
        let n: usize = cnt.iter().map(|&c| c as usize).sum();
        let vals = s.get(17..17 + n).ok_or(Error::Eof)?;
        f(s[0], cnt, vals)?;
        s = &s[17 + n..];
    }
    Ok(())
}

// ---------------------------------------------------------------- decoder

/// Tabella Huffman di decodifica: accesso diretto a 9 bit, poi codici canonici.
#[derive(Clone)]
struct Huff {
    fast: [u16; 512], // (lunghezza << 8 | simbolo), 0 = codice più lungo di 9 bit
    max: [u32; 17],   // primo codice non valido per ogni lunghezza
    off: [i32; 17],   // indice simbolo - codice
    vals: [u8; 256],
}

impl Huff {
    fn new(cnt: &[u8], vals: &[u8]) -> Result<Huff> {
        let mut h = Huff { fast: [0; 512], max: [0; 17], off: [0; 17], vals: [0; 256] };
        if vals.len() > 256 {
            return Err(Error::Corrupt);
        }
        h.vals[..vals.len()].copy_from_slice(vals);
        let (mut code, mut k) = (0u32, 0usize);
        for l in 1..=16 {
            let n = cnt[l - 1] as u32;
            if code + n > 1 << l {
                return Err(Error::Corrupt);
            }
            h.off[l] = k as i32 - code as i32;
            for _ in 0..n {
                if l <= 9 {
                    let s = (code << (9 - l)) as usize;
                    h.fast[s..s + (1 << (9 - l))].fill((l << 8) as u16 | vals[k] as u16);
                }
                code += 1;
                k += 1;
            }
            h.max[l] = code;
            code <<= 1;
        }
        Ok(h)
    }
}

/// Lettore di bit del flusso entropico: toglie i byte 0xFF00 e si ferma sui marker
/// (oltre i quali restituisce zeri).
struct Bits<'a> {
    d: &'a [u8],
    p: usize,
    acc: u64,
    n: u32,
    /// byte di zeri inventati dopo la fine dei dati (marker o EOF)
    pad: u32,
}

impl Bits<'_> {
    fn fill(&mut self) {
        while self.n <= 56 {
            let mut b = 0;
            if let Some(&c) = self.d.get(self.p) {
                if c != 0xFF {
                    b = c;
                    self.p += 1;
                } else if self.d.get(self.p + 1) == Some(&0) {
                    b = 0xFF;
                    self.p += 2;
                } else {
                    self.pad += 1;
                }
            } else {
                self.pad += 1;
            }
            self.acc |= (b as u64) << (56 - self.n);
            self.n += 8;
        }
    }

    fn get(&mut self, k: u32) -> u32 {
        if k == 0 {
            return 0;
        }
        self.fill();
        let v = (self.acc >> (64 - k)) as u32;
        self.acc <<= k;
        self.n -= k;
        v
    }

    /// Legge s bit e li estende col segno (codifica JPEG delle ampiezze).
    fn ext(&mut self, s: u32) -> i32 {
        let v = self.get(s) as i32;
        if s > 0 && v < 1 << (s - 1) { v - (1 << s) + 1 } else { v }
    }

    fn sym(&mut self, h: &Huff) -> Result<u8> {
        self.fill();
        let e = h.fast[(self.acc >> 55) as usize];
        if e != 0 {
            self.acc <<= e >> 8;
            self.n -= (e >> 8) as u32;
            return Ok(e as u8);
        }
        let p = (self.acc >> 48) as u32;
        for l in 10..=16 {
            let c = p >> (16 - l);
            if c < h.max[l] {
                self.acc <<= l;
                self.n -= l as u32;
                return Ok(h.vals[(h.off[l] + c as i32) as usize & 255]);
            }
        }
        Err(Error::Corrupt)
    }

    /// Riallinea dopo un intervallo di restart: salta fino al marker RSTn
    /// (anche oltre dati rovinati) senza superare altri marker.
    /// Dati finiti: oltre 8 byte di zeri inventati già consumati (il buffer ne tiene 8)
    /// e nessun restart più avanti. Il resto della scansione sarebbe solo lavoro a vuoto.
    fn dry(&self) -> bool {
        self.pad > 16 && !matches!(self.d.get(self.p..self.p + 2), Some([0xFF, 0xD0..=0xD7]))
    }

    fn restart(&mut self) {
        self.acc = 0;
        self.n = 0;
        self.pad = 0;
        while let Some(i) = self.d[self.p.min(self.d.len())..].iter().position(|&c| c == 0xFF) {
            self.p += i;
            match self.d.get(self.p + 1) {
                Some(0xD0..=0xD7) => return self.p += 2,
                Some(0 | 0xFF) => self.p += 1,
                _ => return,
            }
        }
    }
}

struct Comp {
    id: u8,
    h: usize,
    v: usize,
    tq: usize,
    td: usize,
    ta: usize,
    bw: usize, // blocchi per riga (fino al bordo dell'MCU)
    bh: usize,
    pred: i32,
    n: usize,       // lato di un blocco nel piano: 8, o meno se la foto si legge ridotta
    up: usize,      // quante volte il piano è dimezzato meno dell'immagine (era già più piccolo)
    s: usize,       // lato dei coefficienti tenuti per ogni blocco
    coef: Vec<i16>, // coefficienti quantizzati in ordine naturale: tutti nel progressivo,
                    // una riga di MCU nel baseline (trasformata appena completa)
    seen: Vec<u64>, // progressivo ridotto: quali coefficienti non tenuti non sono zero
    pl: Vec<u8>,    // piano decodificato, bw*n × bh*n
}

impl Comp {
    /// Prende la memoria per leggere l'immagine dimezzata `k` volte (0..=3); con `dry` la conta soltanto:
    /// byte dei coefficienti e del piano.
    fn size(&mut self, k: u32, (hm, vm): (usize, usize), prog: bool, dry: bool) -> (u64, u64) {
        // un piano già più piccolo dell'immagine, in tutte e due le direzioni, si dimezza meno
        let up = (hm / self.h).ilog2().min((vm / self.v).ilog2()).min(k);
        let n = 8 >> (k - up);
        let (all, rows) = (self.bw * self.bh, if prog { self.bh } else { self.v });
        let s = if prog { n } else { 8 };
        let (coef, seen, pl) = (self.bw * rows * s * s, if s < 8 { all } else { 0 }, all * n * n);
        if !dry {
            (self.n, self.up, self.s) = (n, up as usize, s);
            (self.coef, self.seen, self.pl) = (vec![0; coef], vec![0; seen], vec![128; pl]);
        }
        (2 * coef as u64 + 8 * seen as u64, pl as u64)
    }
}

struct Dec {
    w: usize,
    h: usize,
    hm: usize,
    vm: usize,
    prog: bool,
    comps: Vec<Comp>,
    qt: [[u16; 64]; 4],
    hf: Vec<Huff>, // classe*4 + id
    ri: usize,
    scans: usize,
    adobe: Option<u8>,
    jfif: bool,
    room: Room,
    k: u32, // quante volte dimezzare
}

/// Larghezza e altezza, dall'intestazione del fotogramma.
pub(crate) fn size(b: &[u8]) -> Option<(u32, u32)> {
    let mut p = 2;
    loop {
        p += b.get(p..)?.iter().position(|&c| c == 0xFF)?;
        p += b[p..].iter().position(|&c| c != 0xFF)?;
        let m = b[p];
        p += 1;
        match m {
            0x00 | 0x01 | 0xD0..=0xD8 => {}
            0xC0..=0xCF if !matches!(m, 0xC4 | 0xC8 | 0xCC) => return Some((be16(b, p + 5).ok()? as u32, be16(b, p + 3).ok()? as u32)),
            _ => p += be16(b, p).ok()?.max(2),
        }
    }
}

/// Decodifica un JPEG in un'immagine ARGB opaca. L'orientamento EXIF non è
/// applicato: vedi [`orientation`].
pub(crate) fn decode(d: &[u8], room: Room) -> Result<Image> {
    if !d.starts_with(&[0xFF, 0xD8]) {
        return Err(Error::Format);
    }
    let empty = Huff { fast: [0; 512], max: [0; 17], off: [0; 17], vals: [0; 256] };
    let mut j = Dec {
        w: 0,
        h: 0,
        hm: 1,
        vm: 1,
        prog: false,
        comps: Vec::new(),
        qt: [[1; 64]; 4],
        hf: vec![empty; 8],
        ri: 0,
        scans: 0,
        adobe: None,
        jfif: false,
        room,
        k: 0,
    };
    j.dht(&STD_DHT)?;
    let mut p = 2;
    loop {
        while p < d.len() && d[p] != 0xFF {
            p += 1;
        }
        while p < d.len() && d[p] == 0xFF {
            p += 1;
        }
        let Some(&m) = d.get(p) else { break };
        p += 1;
        match m {
            0xD9 => break,
            0x00 | 0x01 | 0xD0..=0xD8 => continue,
            _ => {}
        }
        // file troncato: si tiene quanto già decodificato
        let Some(s) = be16(d, p).ok().and_then(|n| d.get(p + 2..p + n.max(2))) else { break };
        p += s.len() + 2;
        match m {
            0xC0..=0xC2 => j.sof(s, m == 0xC2)?,
            0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF => return Err(Error::Unsupported),
            0xC4 => j.dht(s)?,
            0xDB => j.dqt(s)?,
            0xDD => j.ri = be16(s, 0)?,
            0xE0 => j.jfif |= s.starts_with(b"JFIF\0"),
            0xEE if s.starts_with(b"Adobe") && s.len() >= 12 => j.adobe = Some(s[11]),
            // un JPEG progressivo ne usa una decina: oltre è solo un modo di far girare a vuoto
            0xDA if j.scans >= 64 => break,
            0xDA => p = j.sos(d, s, p)?,
            _ => {}
        }
    }
    j.output()
}

impl Dec {
    fn sof(&mut self, s: &[u8], prog: bool) -> Result<()> {
        if !self.comps.is_empty() {
            return Err(Error::Corrupt);
        }
        if s.len() < 6 {
            return Err(Error::Eof);
        }
        if s[0] != 8 {
            return Err(Error::Unsupported);
        }
        let (h, w, n) = (be16(s, 1)?, be16(s, 3)?, s[5] as usize);
        if n == 0 || n > 4 || s.len() < 6 + 3 * n {
            return Err(Error::Corrupt);
        }
        for c in s[6..6 + 3 * n].chunks(3) {
            let (h, v, tq) = ((c[1] >> 4) as usize, (c[1] & 15) as usize, c[2] as usize);
            if !(1..=4).contains(&h) || !(1..=4).contains(&v) || tq > 3 {
                return Err(Error::Corrupt);
            }
            self.hm = self.hm.max(h);
            self.vm = self.vm.max(v);
            let (coef, seen, pl) = (Vec::new(), Vec::new(), Vec::new());
            self.comps.push(Comp { id: c[0], h, v, tq, td: 0, ta: 0, bw: 0, bh: 0, pred: 0, n: 8, up: 0, s: 8, coef, seen, pl });
        }
        let (mx, my) = (w.div_ceil(8 * self.hm), h.div_ceil(8 * self.vm));
        self.comps.iter_mut().for_each(|c| (c.bw, c.bh) = (mx * c.h, my * c.v));
        let (most, comps) = ((self.hm, self.vm), core::cell::RefCell::new(&mut self.comps));
        self.k = self.room.fit(w as u32, h as u32, |k, px| {
            // i coefficienti si buttano prima di fare posto ai pixel
            let (coef, pl) = comps.borrow_mut().iter_mut().map(|c| c.size(k.min(3), most, prog, true)).fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
            pl + coef.max(4 * px) + 100 * w as u64
        })?;
        self.comps.iter_mut().for_each(|c| _ = c.size(self.k.min(3), most, prog, false));
        (self.w, self.h, self.prog) = (w, h, prog);
        Ok(())
    }

    fn dht(&mut self, s: &[u8]) -> Result<()> {
        dht_each(s, |id, cnt, vals| {
            let (c, t) = ((id >> 4) as usize, (id & 15) as usize);
            if c > 1 || t > 3 {
                return Err(Error::Corrupt);
            }
            self.hf[c * 4 + t] = Huff::new(cnt, vals)?;
            Ok(())
        })
    }

    fn dqt(&mut self, mut s: &[u8]) -> Result<()> {
        while let Some(&b) = s.first() {
            let (wide, t) = (b >> 4 != 0, (b & 15) as usize);
            let n = if wide { 128 } else { 64 };
            let q = s.get(1..1 + n).ok_or(Error::Eof)?;
            if t > 3 {
                return Err(Error::Corrupt);
            }
            for k in 0..64 {
                self.qt[t][ZZ[k] as usize] = if wide { be16(q, 2 * k)? as u16 } else { q[k] as u16 };
            }
            s = &s[1 + n..];
        }
        Ok(())
    }

    /// Legge l'intestazione di scansione e decodifica i dati che seguono;
    /// restituisce la posizione del marker successivo.
    fn sos(&mut self, d: &[u8], s: &[u8], p: usize) -> Result<usize> {
        let n = *s.first().ok_or(Error::Eof)? as usize;
        if self.comps.is_empty() || n == 0 || n > 4 || s.len() < 4 + 2 * n {
            return Err(Error::Corrupt);
        }
        let mut sc = Vec::with_capacity(n);
        for c in s[1..1 + 2 * n].chunks(2) {
            let k = self.comps.iter().position(|x| x.id == c[0]).ok_or(Error::Corrupt)?;
            let (td, ta) = ((c[1] >> 4) as usize, (c[1] & 15) as usize);
            if td > 3 || ta > 3 {
                return Err(Error::Corrupt);
            }
            (self.comps[k].td, self.comps[k].ta, self.comps[k].pred) = (td, ta, 0);
            sc.push(k);
        }
        let a = &s[1 + 2 * n..];
        let (ss, se, ah, al) = if self.prog {
            (a[0] as usize, a[1] as usize, a[2] >> 4, a[2] & 15)
        } else {
            (0, 63, 0, 0)
        };
        if ss > se || se > 63 || al > 13 || (ss == 0 && se != 0 && self.prog) || (ss > 0 && n > 1) {
            return Err(Error::Corrupt);
        }
        let (mx, my) = if n == 1 {
            let c = &self.comps[sc[0]];
            ((self.w * c.h).div_ceil(self.hm).div_ceil(8), (self.h * c.v).div_ceil(self.vm).div_ceil(8))
        } else {
            (self.w.div_ceil(8 * self.hm), self.h.div_ceil(8 * self.vm))
        };
        self.scans += 1;
        let mut b = Bits { d, p, acc: 0, n: 0, pad: 0 };
        // un errore nei dati salta i blocchi fino al prossimo restart (come libjpeg)
        let (mut left, mut eob, mut bad) = (self.ri, 0u32, false);
        for y in 0..my {
            if b.dry() {
                break;
            }
            for x in 0..mx {
                if self.ri > 0 {
                    if left == 0 {
                        b.restart();
                        sc.iter().for_each(|&k| self.comps[k].pred = 0);
                        (left, eob, bad) = (self.ri, 0, false);
                    }
                    left -= 1;
                }
                for &k in &sc {
                    let c = &mut self.comps[k];
                    let (dc, ac) = (&self.hf[c.td], &self.hf[4 + c.ta]);
                    let (nh, nv) = if n == 1 { (1, 1) } else { (c.h, c.v) };
                    for j in 0..nv {
                        for i in 0..nh {
                            if bad {
                                continue;
                            }
                            let o = (if self.prog { y * nv } else { 0 } + j) * c.bw + x * nh + i;
                            if c.s == 8 {
                                let z = &mut c.coef[o * 64..o * 64 + 64];
                                bad = block(&mut b, dc, ac, &mut c.pred, &mut eob, z, ss, se, ah, al).is_err();
                                continue;
                            }
                            // dei coefficienti che non servono si ricorda solo se sono zero: chi raffina deve saperlo
                            let (s, mut t) = (c.s, [0i16; 64]);
                            let kept = |i: usize| (i / 8 < s && i % 8 < s).then_some((o * s + i / 8) * s + i % 8);
                            let band = ZZ[ss..=se].iter().map(|&i| i as usize);
                            band.clone().for_each(|i| t[i] = kept(i).map_or((c.seen[o] >> i & 1) as i16, |k| c.coef[k]));
                            bad = block(&mut b, dc, ac, &mut c.pred, &mut eob, &mut t, ss, se, ah, al).is_err();
                            band.for_each(|i| match kept(i) {
                                Some(k) => c.coef[k] = t[i],
                                None => c.seen[o] |= ((t[i] != 0) as u64) << i,
                            });
                        }
                    }
                }
            }
            if !self.prog {
                for &k in &sc {
                    let nv = if n == 1 { 1 } else { self.comps[k].v };
                    flush(&mut self.comps[k], &self.qt, y * nv, nv);
                }
            }
        }
        Ok(b.p)
    }

    fn output(mut self) -> Result<Image> {
        if self.comps.is_empty() {
            return Err(Error::Format);
        }
        if self.scans == 0 {
            return Err(Error::Eof);
        }
        // oltre le 3 dimezzate dell'IDCT si riduce mediando i pixel
        let k = self.k.min(3);
        let (w, h) = (self.w.div_ceil(1 << k), self.h.div_ceil(1 << k));
        for c in &mut self.comps {
            if self.prog {
                flush(c, &self.qt, 0, c.bh);
            }
            (c.coef, c.seen) = (Vec::new(), Vec::new());
        }
        // i piani più piccoli dell'immagine si ricampionano una riga per volta
        let mut ups: Vec<Option<Up>> = self.comps.iter().map(|c| Up::new(c, (self.hm, self.vm), w, h)).collect();
        let ids: Vec<u8> = self.comps.iter().map(|c| c.id).collect();
        let rgb = self.adobe == Some(0) || (self.adobe.is_none() && !self.jfif && ids == b"RGB");
        let argb = |(r, g, b): (u8, u8, u8)| 0xFF00_0000 | (r as u32) << 16 | (g as u32) << 8 | b as u32;
        let adobe = self.adobe;
        let cmyk = |c: u8, m: u8, y: u8, k: u8| {
            let (mut v, k) = ([c, m, y], k as u32);
            if adobe == Some(2) {
                let (r, g, b) = ycc(v[0], v[1], v[2]);
                v = [255 - r, 255 - g, 255 - b];
            }
            // Adobe salva CMYK invertito
            let f = |x: u8| match adobe {
                Some(_) => ((x as u32 * k + 127) / 255) as u8,
                None => (((255 - x as u32) * (255 - k) + 127) / 255) as u8,
            };
            argb((f(v[0]), f(v[1]), f(v[2])))
        };
        let (mut out, mut px) = (Shrink::new(w as u32, h as u32, self.k - k), vec![0; w]);
        for y in 0..h {
            for (u, c) in ups.iter_mut().zip(&self.comps) {
                if let Some(u) = u {
                    u.row(c, y);
                }
            }
            let r = |k: usize| match &ups[k] {
                Some(u) => &u.out[..w],
                None => &self.comps[k].pl[y * self.comps[k].bw * self.comps[k].n..][..w],
            };
            let to = px.iter_mut().zip(r(0));
            match ups.len() {
                3 if rgb => to.zip(r(1)).zip(r(2)).for_each(|(((p, &r), &g), &b)| *p = argb((r, g, b))),
                3 => to.zip(r(1)).zip(r(2)).for_each(|(((p, &y), &cb), &cr)| *p = argb(ycc(y, cb, cr))),
                4 => to.zip(r(1)).zip(r(2)).zip(r(3)).for_each(|((((p, &c), &m), &y), &k)| *p = cmyk(c, m, y, k)),
                _ => to.for_each(|(p, &g)| *p = argb((g, g, g))),
            }
            out.row(&px);
        }
        Ok(out.done())
    }
}

/// Dequantizza e trasforma `n` righe di blocchi del buffer, a partire dalla riga
/// `r0` del piano; azzera il buffer per la riga successiva.
fn flush(c: &mut Comp, qt: &[[u16; 64]; 4], r0: usize, rows: usize) {
    let (q, n, s, pw) = (&qt[c.tq], c.n, c.s, c.bw * c.n);
    let mut t = [0i32; 64];
    for (i, z) in c.coef[..rows * c.bw * s * s].chunks_mut(s * s).enumerate() {
        let (r, x) = (r0 + i / c.bw, i % c.bw);
        if r >= c.bh {
            break;
        }
        let o = &mut c.pl[(r * pw + x) * n..];
        if n == 1 || z[1..].iter().all(|&v| v == 0) {
            // solo DC: blocco piatto, stesso risultato dell'IDCT completa
            let v = (((z[0] as i32 * q[0] as i32).clamp(-8191, 8191) + 4) >> 3) + 128;
            (0..n).for_each(|r| o[r * pw..r * pw + n].fill(v.clamp(0, 255) as u8));
        } else {
            for k in 0..n * n {
                let (k, i) = (k / n * 8 + k % n, k / n * s + k % n);
                t[k] = (z[i] as i32 * q[k] as i32).clamp(-32767, 32767);
            }
            if n == 8 { idct(&t, o, pw) } else { idct_small(&t, n, o, pw) }
        }
        z.fill(0);
    }
}

/// Decodifica un blocco per la scansione corrente (baseline, oppure prima passata
/// o raffinamento progressivo DC/AC). `z` è in ordine naturale.
#[allow(clippy::too_many_arguments)]
fn block(
    b: &mut Bits, dc: &Huff, ac: &Huff, pred: &mut i32, eob: &mut u32, z: &mut [i16],
    ss: usize, se: usize, ah: u8, al: u8,
) -> Result<()> {
    if ah == 0 {
        if ss == 0 {
            let s = b.sym(dc)? as u32;
            if s > 16 {
                return Err(Error::Corrupt);
            }
            *pred = pred.wrapping_add(b.ext(s));
            z[0] = (*pred << al) as i16;
        }
        if se == 0 {
            return Ok(());
        }
        if *eob > 0 {
            *eob -= 1;
            return Ok(());
        }
        let mut k = ss.max(1);
        while k <= se {
            let rs = b.sym(ac)?;
            let (r, s) = ((rs >> 4) as usize, (rs & 15) as u32);
            if s == 0 {
                if r < 15 {
                    *eob = (1 << r) - 1 + b.get(r as u32);
                    break;
                }
                k += 16;
                continue;
            }
            k += r;
            if k > 63 {
                return Err(Error::Corrupt);
            }
            z[ZZ[k] as usize] = (b.ext(s) << al) as i16;
            k += 1;
        }
    } else if ss == 0 {
        if b.get(1) != 0 {
            z[0] |= 1 << al;
        }
    } else {
        // raffinamento AC: un bit in più per i coefficienti già non nulli,
        // nuovi coefficienti ±1 al posto degli zeri
        let (p1, m1) = (1i16 << al, -1i16 << al);
        let mut k = ss;
        let fix = |b: &mut Bits, c: &mut i16| {
            if b.get(1) != 0 && *c & p1 == 0 {
                *c = c.wrapping_add(if *c >= 0 { p1 } else { m1 });
            }
        };
        if *eob == 0 {
            while k <= se {
                let rs = b.sym(ac)?;
                let (mut r, s) = (rs >> 4, rs & 15);
                let mut v = 0;
                if s == 0 {
                    if r < 15 {
                        *eob = (1 << r) + b.get(r as u32);
                        break;
                    }
                } else {
                    v = if b.get(1) != 0 { p1 } else { m1 };
                }
                while k <= se {
                    let c = &mut z[ZZ[k] as usize];
                    if *c != 0 {
                        fix(b, c);
                    } else if r == 0 {
                        *c = v;
                        k += 1;
                        break;
                    } else {
                        r -= 1;
                    }
                    k += 1;
                }
            }
        }
        if *eob > 0 {
            for &n in &ZZ[k.min(se + 1)..=se] {
                let c = &mut z[n as usize];
                if *c != 0 {
                    fix(b, c);
                }
            }
            *eob -= 1;
        }
    }
    Ok(())
}

/// IDCT 1D intera (costanti in 12 bit, come jidctint/stb_image): restituisce le
/// 8 uscite già arrotondate di `bias` e scalate di `sh`.
#[inline(always)]
fn idct1(s: [i32; 8], bias: i32, sh: u32) -> [i32; 8] {
    let p1 = (s[2] + s[6]) * 2217;
    let (t2, t3) = (p1 - s[6] * 7567, p1 + s[2] * 3135);
    let (t0, t1) = ((s[0] + s[4]) << 12, (s[0] - s[4]) << 12);
    let (x0, x1, x2, x3) = (t0 + t3 + bias, t1 + t2 + bias, t1 - t2 + bias, t0 - t3 + bias);
    let (t0, t1, t2, t3) = (s[7], s[5], s[3], s[1]);
    let p5 = (t0 + t2 + t1 + t3) * 4816;
    let p1 = p5 - (t0 + t3) * 3685;
    let p2 = p5 - (t1 + t2) * 10497;
    let (p3, p4) = ((t0 + t2) * -8034, (t1 + t3) * -1597);
    let (t0, t1, t2, t3) = (t0 * 1223 + p1 + p3, t1 * 8410 + p2 + p4, t2 * 12586 + p2 + p3, t3 * 6149 + p1 + p4);
    [
        (x0 + t3) >> sh, (x1 + t2) >> sh, (x2 + t1) >> sh, (x3 + t0) >> sh,
        (x3 - t0) >> sh, (x2 - t1) >> sh, (x1 - t2) >> sh, (x0 - t3) >> sh,
    ]
}

/// IDCT 8x8 di coefficienti dequantizzati (ordine naturale) in pixel 0..255.
fn idct(c: &[i32; 64], out: &mut [u8], stride: usize) {
    let mut v = [0i32; 64];
    for i in 0..8 {
        let r = if (1..8).all(|k| c[k * 8 + i] == 0) {
            [c[i] * 4; 8]
        } else {
            idct1(core::array::from_fn(|k| c[k * 8 + i]), 512, 10)
        };
        for k in 0..8 {
            v[k * 8 + i] = r[k].clamp(-32767, 32767);
        }
    }
    for y in 0..8 {
        let r = idct1(core::array::from_fn(|x| v[y * 8 + x]), 65536 + (128 << 17), 17);
        for x in 0..8 {
            out[y * stride + x] = r[x].clamp(0, 255) as u8;
        }
    }
}

/// IDCT dei soli `n`×`n` coefficienti più bassi (n = 4 o 2): lo stesso blocco con `n` pixel per lato.
fn idct_small(c: &[i32; 64], n: usize, out: &mut [u8], stride: usize) {
    // 1/√8, cos(π/8)/2 e cos(3π/8)/2 in 12 bit
    let one = |x: [i32; 4]| {
        let (a, b) = ((x[0] + x[2]) * 1448, (x[0] - x[2]) * 1448);
        let (c, d) = (x[1] * 1892 + x[3] * 784, x[1] * 784 - x[3] * 1892);
        if n == 4 { [a + c, b + d, b - d, a - c] } else { [a + x[1] * 1448, a - x[1] * 1448, 0, 0] }
    };
    let col: [[i32; 4]; 4] = core::array::from_fn(|u| one(core::array::from_fn(|v| if u < n && v < n { c[v * 8 + u] } else { 0 })));
    for y in 0..n {
        let r = one(core::array::from_fn(|u| (col[u][y] + 512) >> 10));
        for x in 0..n {
            out[y * stride + x] = (((r[x] + (1 << 13)) >> 14) + 128).clamp(0, 255) as u8;
        }
    }
}

/// Per ogni coordinata d'uscita: i due campioni vicini e il peso del secondo
/// (su 2*fm), con centri dei campioni allineati come in JFIF.
fn axis(n: usize, f: usize, fm: usize, lim: usize) -> Vec<(usize, usize, u32)> {
    let den = 2 * fm as i64;
    let cl = |x: i64| x.clamp(0, lim as i64 - 1) as usize;
    (0..n as i64)
        .map(|i| {
            let num = (2 * i + 1) * f as i64 - fm as i64;
            let i0 = num.div_euclid(den);
            (cl(i0), cl(i0 + 1), num.rem_euclid(den) as u32)
        })
        .collect()
}

/// Porta un piano più piccolo dell'immagine alla sua risoluzione, una riga per volta, con interpolazione
/// bilineare.
struct Up {
    xs: Vec<(usize, usize, u32)>,
    ys: Vec<(usize, usize, u32)>,
    dx: u32,
    dy: u32,
    t: Vec<u32>,
    out: Vec<u8>,
}

impl Up {
    fn new(c: &Comp, (hm, vm): (usize, usize), w: usize, h: usize) -> Option<Up> {
        let (fx, fy) = (c.h << c.up, c.v << c.up);
        if (fx, fy) == (hm, vm) {
            return None;
        }
        let xs = axis(w, fx, hm, (w * fx).div_ceil(hm));
        let t = vec![0; xs.last().map_or(0, |x| x.1 + 1)];
        Some(Up { xs, ys: axis(h, fy, vm, (h * fy).div_ceil(vm)), dx: 2 * hm as u32, dy: 2 * vm as u32, t, out: vec![0; w] })
    }

    fn row(&mut self, c: &Comp, y: usize) {
        let (dx, dy, (y0, y1, wy)) = (self.dx, self.dy, self.ys[y]);
        // prima la media verticale di riga, poi l'orizzontale
        let r = |y: usize| &c.pl[y * c.bw * c.n..];
        self.t.iter_mut().zip(r(y0).iter().zip(r(y1))).for_each(|(v, (&a, &b))| *v = a as u32 * (dy - wy) + b as u32 * wy);
        let (den, sh) = (dx * dy, (dx * dy).trailing_zeros());
        let pow2 = den.is_power_of_two();
        for (o, &(x0, x1, wx)) in self.out.iter_mut().zip(&self.xs) {
            let v = self.t[x0] * (dx - wx) + self.t[x1] * wx + den / 2;
            *o = (if pow2 { v >> sh } else { v / den }) as u8;
        }
    }
}

/// YCbCr (JFIF, pieno intervallo) → RGB in virgola fissa a 16 bit.
fn ycc(y: u8, cb: u8, cr: u8) -> (u8, u8, u8) {
    let (y, cb, cr) = (((y as i32) << 16) + 32768, cb as i32 - 128, cr as i32 - 128);
    let c = |v: i32| (v >> 16).clamp(0, 255) as u8;
    (c(y + 91881 * cr), c(y - 22554 * cb - 46802 * cr), c(y + 116130 * cb))
}

// ---------------------------------------------------------------- EXIF

/// Campi EXIF principali. Le frazioni sono (numeratore, denominatore).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Exif {
    pub make: String,
    pub model: String,
    /// Data dello scatto "AAAA:MM:GG hh:mm:ss" (originale, o del file se manca).
    pub date: String,
    /// Orientamento 1..8 (1 = normale, 3 = 180°, 6 = 90° orario, 8 = 90° antiorario).
    pub orientation: u8,
    /// Tempo di esposizione in secondi.
    pub exposure: Option<(u32, u32)>,
    pub fnumber: Option<(u32, u32)>,
    pub iso: Option<u32>,
    /// Lunghezza focale in mm.
    pub focal: Option<(u32, u32)>,
    /// Latitudine e longitudine in gradi decimali (sud e ovest negativi).
    pub gps: Option<(f64, f64)>,
    /// Altitudine in metri (sotto il livello del mare negativa).
    pub altitude: Option<f64>,
}

/// Lettore TIFF dentro APP1 "Exif".
struct Tiff<'a> {
    t: &'a [u8],
    le: bool,
}

impl Tiff<'_> {
    fn u(&self, o: usize, n: usize) -> Option<u32> {
        let b = self.t.get(o..o + n)?;
        let f = |a: u32, &x: &u8| a << 8 | x as u32;
        Some(if self.le { b.iter().rev().fold(0, f) } else { b.iter().fold(0, f) })
    }

    /// Voci di una IFD: (tag, tipo, conteggio, posizione del valore).
    fn ifd(&self, o: usize) -> Vec<(u16, u16, usize, usize)> {
        let n = self.u(o, 2).unwrap_or(0) as usize;
        (0..n.min(512))
            .filter_map(|i| {
                let e = o + 2 + 12 * i;
                let (tag, ty, cnt) = (self.u(e, 2)? as u16, self.u(e + 2, 2)? as u16, self.u(e + 4, 4)? as usize);
                let size = [0, 1, 1, 2, 4, 8, 1, 1, 2, 4, 8, 4, 8].get(ty as usize).copied().unwrap_or(0) * cnt;
                Some((tag, ty, cnt, if size <= 4 { e + 8 } else { self.u(e + 8, 4)? as usize }))
            })
            .collect()
    }

    fn int(&self, ty: u16, o: usize) -> Option<u32> {
        match ty {
            1 | 7 => self.u(o, 1),
            3 => self.u(o, 2),
            4 | 9 => self.u(o, 4),
            _ => None,
        }
    }

    fn rat(&self, o: usize) -> Option<(u32, u32)> {
        Some((self.u(o, 4)?, self.u(o + 4, 4)?))
    }

    fn str(&self, cnt: usize, o: usize) -> String {
        let b = self.t.get(o..o + cnt).unwrap_or(&[]);
        let b = &b[..b.iter().position(|&c| c == 0).unwrap_or(b.len())];
        String::from(String::from_utf8_lossy(b).trim())
    }

    /// Tre razionali gradi/minuti/secondi in gradi decimali.
    fn dms(&self, o: usize) -> Option<f64> {
        (0..3).try_fold(0.0, |a, i| {
            let (n, d) = self.rat(o + 8 * i)?;
            Some(a + if d == 0 { 0.0 } else { n as f64 / d as f64 / [1.0, 60.0, 3600.0][i] })
        })
    }
}

/// Segmento APP1 EXIF (dati TIFF) prima dell'inizio della scansione.
fn exif_tiff(d: &[u8]) -> Option<&[u8]> {
    if !d.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let mut p = 2;
    while d.get(p) == Some(&0xFF) {
        let m = *d.get(p + 1)?;
        if m == 0xFF {
            p += 1;
            continue;
        }
        if m == 0xDA || m == 0xD9 {
            return None;
        }
        let s = d.get(p + 4..p + 2 + be16(d, p + 2).ok()?)?;
        if m == 0xE1 && s.starts_with(b"Exif\0\0") {
            return Some(&s[6..]);
        }
        p += 2 + be16(d, p + 2).ok()?;
    }
    None
}

/// Legge i campi EXIF principali; None se il file non ha un blocco EXIF valido.
pub fn exif(d: &[u8]) -> Option<Exif> {
    let t = exif_tiff(d)?;
    let r = Tiff { t, le: t.starts_with(b"II") };
    if !t.starts_with(b"II") && !t.starts_with(b"MM") || r.u(2, 2)? != 42 {
        return None;
    }
    let mut e = Exif { orientation: 1, ..Exif::default() };
    let (mut sub, mut gps) = (None, None);
    for (tag, ty, cnt, o) in r.ifd(r.u(4, 4)? as usize) {
        match tag {
            0x010F => e.make = r.str(cnt, o),
            0x0110 => e.model = r.str(cnt, o),
            0x0112 => e.orientation = r.int(ty, o).filter(|v| (1..=8).contains(v)).unwrap_or(1) as u8,
            0x0132 => e.date = r.str(cnt, o),
            0x8769 => sub = r.int(ty, o),
            0x8825 => gps = r.int(ty, o),
            _ => {}
        }
    }
    for (tag, ty, cnt, o) in sub.map(|o| r.ifd(o as usize)).unwrap_or_default() {
        match tag {
            0x829A => e.exposure = r.rat(o),
            0x829D => e.fnumber = r.rat(o),
            0x8827 => e.iso = r.int(ty, o),
            0x9003 => e.date = r.str(cnt, o),
            0x920A => e.focal = r.rat(o),
            _ => {}
        }
    }
    let (mut lat, mut lon, mut sign, mut alt) = (None, None, [1.0f64; 3], None);
    for (tag, _, _, o) in gps.map(|o| r.ifd(o as usize)).unwrap_or_default() {
        match tag {
            1 if matches!(r.u(o, 1), Some(0x53)) => sign[0] = -1.0, // 'S'
            3 if matches!(r.u(o, 1), Some(0x57)) => sign[1] = -1.0, // 'W'
            5 if r.u(o, 1) == Some(1) => sign[2] = -1.0,
            2 => lat = r.dms(o),
            4 => lon = r.dms(o),
            6 => alt = r.rat(o).filter(|r| r.1 != 0).map(|(n, d)| n as f64 / d as f64),
            _ => {}
        }
    }
    e.gps = lat.zip(lon).map(|(a, b)| (a * sign[0], b * sign[1]));
    e.altitude = alt.map(|a| a * sign[2]);
    Some(e)
}

/// Il JPEG `d` con un segmento EXIF nuovo dopo SOI (quello vecchio, se c'era, resta dopo ma chi
/// legge prende il primo). Scrive marca, modello, orientamento, data, tempo, diaframma, ISO e focale;
/// la posizione no (la Fotocamera la tiene spenta).
pub fn with_exif(d: &[u8], e: &Exif) -> Vec<u8> {
    type Voce = (u16, u16, u32, Vec<u8>);
    let txt = |t: u16, s: &str| -> Option<Voce> {
        let mut v = s.as_bytes().to_vec();
        v.push(0);
        (!s.is_empty()).then(|| (t, 2, v.len() as u32, v))
    };
    let rat = |t: u16, r: Option<(u32, u32)>| r.map(|(n, d)| (t, 5, 1, [n.to_le_bytes(), d.to_le_bytes()].concat()));
    let short = |t: u16, v: u16| (t, 3, 1, v.to_le_bytes().to_vec());
    let sub: Vec<Voce> = [rat(0x829A, e.exposure), rat(0x829D, e.fnumber), e.iso.map(|i| short(0x8827, i.min(65535) as u16)), txt(0x9003, &e.date), rat(0x920A, e.focal)].into_iter().flatten().collect();
    let size = |v: &[Voce]| 6 + 12 * v.len() + v.iter().map(|x| if x.3.len() > 4 { x.3.len() } else { 0 }).sum::<usize>();
    let mut ifd0: Vec<Voce> = [txt(0x010F, &e.make), txt(0x0110, &e.model), Some(short(0x0112, e.orientation.max(1) as u16)), txt(0x0132, &e.date)].into_iter().flatten().collect();
    ifd0.push((0x8769, 4, 1, alloc::vec![0; 4]));
    let at_sub = (8 + size(&ifd0)) as u32;
    ifd0.last_mut().unwrap().3 = at_sub.to_le_bytes().to_vec();
    let mut t = b"II*\0\x08\0\0\0".to_vec();
    for (v, base) in [(&ifd0, 8usize), (&sub, at_sub as usize)] {
        let mut data = base + 6 + 12 * v.len();
        let mut tail = Vec::new();
        t.extend_from_slice(&(v.len() as u16).to_le_bytes());
        for (tag, ty, n, b) in v.iter() {
            t.extend_from_slice(&tag.to_le_bytes());
            t.extend_from_slice(&ty.to_le_bytes());
            t.extend_from_slice(&n.to_le_bytes());
            if b.len() > 4 {
                t.extend_from_slice(&(data as u32).to_le_bytes());
                tail.extend_from_slice(b);
                data += b.len();
            } else {
                let mut w = [0u8; 4];
                w[..b.len()].copy_from_slice(b);
                t.extend_from_slice(&w);
            }
        }
        t.extend_from_slice(&[0; 4]);
        t.extend_from_slice(&tail);
    }
    let mut o = Vec::with_capacity(d.len() + t.len() + 12);
    o.extend_from_slice(&d[..2.min(d.len())]);
    o.extend_from_slice(&[0xFF, 0xE1]);
    o.extend_from_slice(&((t.len() + 8) as u16).to_be_bytes());
    o.extend_from_slice(b"Exif\0\0");
    o.extend_from_slice(&t);
    o.extend_from_slice(d.get(2..).unwrap_or(&[]));
    o
}

/// Orientamento EXIF 1..8 (1 se assente).
pub fn orientation(d: &[u8]) -> u8 {
    exif(d).map_or(1, |e| e.orientation)
}

// ---------------------------------------------------------------- encoder

/// Codifica in JPEG baseline: 4:2:0 sotto qualità 90, 4:4:4 da 90 in su.
pub fn encode(img: &Image, quality: u8) -> Result<Vec<u8>> {
    encode_with(img, quality, quality < 90, false)
}

/// Codifica con scelta esplicita: `sub` = croma 4:2:0 (altrimenti 4:4:4),
/// `opt` = tabelle Huffman ottimizzate (due passate, file più piccolo).
/// Le immagini con R=G=B ovunque escono in scala di grigi; l'alfa è ignorato.
pub fn encode_with(img: &Image, quality: u8, sub: bool, opt: bool) -> Result<Vec<u8>> {
    let (w, h) = (img.w as usize, img.h as usize);
    if w == 0 || h == 0 || w > 65535 || h > 65535 || img.px.len() != w * h {
        return Err(Error::Format);
    }
    let gray = img.px.iter().all(|&p| (p >> 16) as u8 == (p >> 8) as u8 && (p >> 8) as u8 == p as u8);
    let sub = sub && !gray;
    let nc = if gray { 1 } else { 3 };
    let m = if sub { 16 } else { 8 };
    let (pw, ph) = (w.next_multiple_of(m), h.next_multiple_of(m));

    // piani Y, Cb, Cr col bordo replicato fino all'MCU
    let mut pl = vec![vec![0u8; pw * ph]; nc];
    for y in 0..ph {
        for x in 0..pw {
            let p = img.px[y.min(h - 1) * w + x.min(w - 1)];
            let (r, g, b) = ((p >> 16 & 255) as i32, (p >> 8 & 255) as i32, (p & 255) as i32);
            let i = y * pw + x;
            pl[0][i] = ((19595 * r + 38470 * g + 7471 * b + 32768) >> 16) as u8;
            if !gray {
                pl[1][i] = ((-11059 * r - 21709 * g + 32768 * b + (128 << 16) + 32767) >> 16) as u8;
                pl[2][i] = ((32768 * r - 27439 * g - 5329 * b + (128 << 16) + 32767) >> 16) as u8;
            }
        }
    }
    let cw = if sub { pw / 2 } else { pw };
    if sub {
        for c in &mut pl[1..] {
            let s = |x, y| c[y * pw + x] as u32;
            let half: Vec<u8> = (0..ph / 2)
                .flat_map(|y| (0..cw).map(move |x| (y, x)))
                .map(|(y, x)| ((s(2 * x, 2 * y) + s(2 * x + 1, 2 * y) + s(2 * x, 2 * y + 1) + s(2 * x + 1, 2 * y + 1) + 1 + (x as u32 & 1)) / 4) as u8)
                .collect();
            *c = half;
        }
    }

    // tabelle di quantizzazione scalate (IJG) e divisori per la FDCT AAN
    let q = quality.clamp(1, 100) as u32;
    let sc = if q < 50 { 5000 / q } else { 200 - 2 * q };
    let qt: [[u8; 64]; 2] = core::array::from_fn(|t| core::array::from_fn(|i| ((QBASE[t][i] as u32 * sc + 50) / 100).clamp(1, 255) as u8));
    const AAN: [f32; 8] = [1.0, 1.3870399, 1.306563, 1.1758756, 1.0, 0.78569496, 0.5411961, 0.27589938];
    let div: [[f32; 64]; 2] = core::array::from_fn(|t| core::array::from_fn(|i| 1.0 / (qt[t][i] as f32 * AAN[i / 8] * AAN[i % 8] * 8.0)));

    // simboli Huffman di tutti i blocchi in ordine di MCU, senza tenerli in memoria
    // (con l'Huffman ottimizzato si fa due volte: conteggio e scrittura)
    let walk = |f: &mut dyn FnMut(usize, u8, u32, u32)| {
        let mut pred = [0i32; 3];
        for my in 0..ph / m {
            for mx in 0..pw / m {
                for c in 0..nc {
                    let (n, stride) = if c == 0 && sub { (2, pw) } else { (1, if c == 0 { pw } else { cw }) };
                    for j in 0..n {
                        for i in 0..n {
                            let z = fdct(&pl[c], stride, mx * n + i, my * n + j, &div[c.min(1)]);
                            symbols(&z, &mut pred[c], 2 * c.min(1), f);
                        }
                    }
                }
            }
        }
    };

    // tabelle Huffman: standard oppure costruite dalle frequenze reali
    let nt = if gray { 2 } else { 4 };
    let mut dht: Vec<u8> = Vec::new();
    if opt {
        let mut freq = vec![[0u32; 256]; nt];
        walk(&mut |t, s, _, _| freq[t][s as usize] += 1);
        for (t, f) in freq.iter().enumerate() {
            dht.push(((t & 1) << 4 | t >> 1) as u8);
            dht.extend(opt_table(f));
        }
    } else {
        dht.extend(&STD_DHT[..if gray { 29 + 179 } else { 416 }]);
    }
    let mut codes = Vec::new();
    dht_each(&dht, |_, cnt, vals| {
        let mut e = [(0u32, 0u32); 256];
        let (mut code, mut k) = (0, 0);
        for l in 1..=16 {
            for _ in 0..cnt[l - 1] {
                e[vals[k] as usize] = (code, l as u32);
                code += 1;
                k += 1;
            }
            code <<= 1;
        }
        codes.push(e);
        Ok(())
    })?;

    // intestazioni
    let mut o = vec![0xFF, 0xD8];
    seg(&mut o, 0xE0, b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0");
    let mut b = Vec::new();
    for (t, q) in qt.iter().enumerate().take(if gray { 1 } else { 2 }) {
        b.push(t as u8);
        b.extend(ZZ.iter().map(|&n| q[n as usize]));
    }
    seg(&mut o, 0xDB, &b);
    b = vec![8, (h >> 8) as u8, h as u8, (w >> 8) as u8, w as u8, nc as u8];
    for c in 0..nc {
        b.extend([c as u8 + 1, if c == 0 && sub { 0x22 } else { 0x11 }, c.min(1) as u8]);
    }
    seg(&mut o, 0xC0, &b);
    seg(&mut o, 0xC4, &dht);
    b = vec![nc as u8];
    for c in 0..nc {
        b.extend([c as u8 + 1, (c.min(1) * 0x11) as u8]);
    }
    b.extend([0, 63, 0]);
    seg(&mut o, 0xDA, &b);

    // dati entropici
    let (mut acc, mut n) = (0u32, 0u32);
    let mut put = |o: &mut Vec<u8>, v: u32, k: u32| {
        acc = acc << k | (v & ((1 << k) - 1));
        n += k;
        while n >= 8 {
            n -= 8;
            let x = (acc >> n) as u8;
            o.push(x);
            if x == 0xFF {
                o.push(0);
            }
        }
    };
    walk(&mut |t, s, v, k| {
        let (c, l) = codes[t][s as usize];
        put(&mut o, c, l);
        put(&mut o, v, k);
    });
    put(&mut o, 0x7F, 7); // completa l'ultimo byte con bit a 1
    o.extend([0xFF, 0xD9]);
    Ok(o)
}

fn seg(o: &mut Vec<u8>, m: u8, b: &[u8]) {
    o.extend([0xFF, m]);
    o.extend(((b.len() + 2) as u16).to_be_bytes());
    o.extend(b);
}

/// FDCT AAN in virgola mobile su una riga o colonna (passo s da o).
#[inline(always)]
pub(crate) fn fdct1(d: &mut [f32; 64], o: usize, s: usize) {
    let g = |i: usize| d[o + i * s];
    let (t0, t7, t1, t6) = (g(0) + g(7), g(0) - g(7), g(1) + g(6), g(1) - g(6));
    let (t2, t5, t3, t4) = (g(2) + g(5), g(2) - g(5), g(3) + g(4), g(3) - g(4));
    let (t10, t13, t11, t12) = (t0 + t3, t0 - t3, t1 + t2, t1 - t2);
    let z1 = (t12 + t13) * 0.70710677;
    let (t10b, t11b, t12b) = (t4 + t5, t5 + t6, t6 + t7);
    let z5 = (t10b - t12b) * 0.38268343;
    let (z2, z4, z3) = (0.5411961 * t10b + z5, 1.306563 * t12b + z5, t11b * 0.70710677);
    let (z11, z13) = (t7 + z3, t7 - z3);
    let r = [t10 + t11, z11 + z4, t13 + z1, z13 - z2, t10 - t11, z13 + z2, t13 - z1, z11 - z4];
    for (i, v) in r.into_iter().enumerate() {
        d[o + i * s] = v;
    }
}

/// Blocco 8x8 di un piano → coefficienti quantizzati in ordine zigzag.
fn fdct(pl: &[u8], stride: usize, bx: usize, by: usize, div: &[f32; 64]) -> [i16; 64] {
    let mut d: [f32; 64] = core::array::from_fn(|i| pl[(by * 8 + i / 8) * stride + bx * 8 + i % 8] as f32 - 128.0);
    (0..8).for_each(|i| fdct1(&mut d, i * 8, 1));
    (0..8).for_each(|i| fdct1(&mut d, i, 8));
    core::array::from_fn(|k| {
        let n = ZZ[k] as usize;
        let v = d[n] * div[n];
        let r = if v < 0.0 { -((0.5 - v) as i32) } else { (v + 0.5) as i32 };
        let lim = if k == 0 { 2047 } else { 1023 };
        r.clamp(-lim, lim) as i16
    })
}

/// Ampiezza JPEG: (categoria, bit da scrivere).
fn mag(v: i32) -> (u8, u32) {
    let s = 32 - v.unsigned_abs().leading_zeros();
    (s as u8, if v < 0 { (v - 1) as u32 & ((1 << s) - 1) } else { v as u32 })
}

/// Simboli Huffman di un blocco zigzag: f(tabella, simbolo, bit, n. bit), con
/// tabella `t` per il DC e `t + 1` per gli AC.
fn symbols(z: &[i16; 64], pred: &mut i32, t: usize, f: &mut dyn FnMut(usize, u8, u32, u32)) {
    let (s, v) = mag(z[0] as i32 - *pred);
    *pred = z[0] as i32;
    f(t, s, v, s as u32);
    let mut run = 0;
    for &x in &z[1..] {
        if x == 0 {
            run += 1;
            continue;
        }
        while run >= 16 {
            f(t + 1, 0xF0, 0, 0);
            run -= 16;
        }
        let (s, v) = mag(x as i32);
        f(t + 1, run << 4 | s, v, s as u32);
        run = 0;
    }
    if run > 0 {
        f(t + 1, 0, 0, 0);
    }
}

/// Tabella Huffman ottima limitata a 16 bit (Annex K.2): 16 conteggi + simboli.
fn opt_table(freq: &[u32; 256]) -> Vec<u8> {
    let mut f = [0u64; 257];
    for (a, &b) in f.iter_mut().zip(freq) {
        *a = b as u64;
    }
    if f.iter().all(|&x| x == 0) {
        f[0] = 1;
    }
    f[256] = 1; // simbolo riservato: nessun codice di soli 1
    let (mut size, mut next) = ([0usize; 257], [usize::MAX; 257]);
    loop {
        let (mut c1, mut c2) = (usize::MAX, usize::MAX);
        for i in 0..257 {
            if f[i] == 0 {
                continue;
            }
            if c1 == usize::MAX || f[i] <= f[c1] {
                (c2, c1) = (c1, i);
            } else if c2 == usize::MAX || f[i] <= f[c2] {
                c2 = i;
            }
        }
        if c2 == usize::MAX {
            break;
        }
        f[c1] += f[c2];
        f[c2] = 0;
        // allunga di un bit i codici di entrambi i rami e unisce le catene
        for (mut c, link) in [(c1, true), (c2, false)] {
            size[c] += 1;
            while next[c] != usize::MAX {
                c = next[c];
                size[c] += 1;
            }
            if link {
                next[c] = c2;
            }
        }
    }
    let mut bits = [0u32; 258];
    size.iter().filter(|&&s| s > 0).for_each(|&s| bits[s] += 1);
    for i in (17..258).rev() {
        while bits[i] > 0 {
            let mut j = i - 2;
            while bits[j] == 0 {
                j -= 1;
            }
            bits[i] -= 2;
            bits[i - 1] += 1;
            bits[j + 1] += 2;
            bits[j] -= 1;
        }
    }
    let mut i = 16;
    while bits[i] == 0 {
        i -= 1;
    }
    bits[i] -= 1;
    let mut t: Vec<u8> = bits[1..17].iter().map(|&b| b as u8).collect();
    for l in 1..258 {
        t.extend((0..256).filter(|&s| size[s] == l).map(|s| s as u8));
    }
    t
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::image::decode;

    #[test]
    fn exif_scritto_si_rilegge() {
        let img = Image { w: 8, h: 8, px: alloc::vec![0xFF80_4020; 64] };
        let j = encode(&img, 80).unwrap();
        let e = Exif { make: "HaikuOS".into(), model: "Webcam USB".into(), date: "2026:12:20 19:40:00".into(), orientation: 1, exposure: Some((1, 60)), iso: Some(400), ..Exif::default() };
        let w = with_exif(&j, &e);
        assert_eq!(exif(&w).unwrap(), e);
        assert_eq!(decode(&w).unwrap().w, 8);
    }

    macro_rules! fx {
        ($n:literal) => {
            (
                $n,
                include_bytes!(concat!("../../tests/data/", $n, ".jpg")) as &[u8],
                include_bytes!(concat!("../../tests/data/", $n, ".rgb")) as &[u8],
            )
        };
    }

    /// File di ImageMagick, ffmpeg e PIL con il riferimento RGB decodificato da PIL.
    const FIX: [(&str, &[u8], &[u8]); 14] = [
        fx!("b420"), fx!("b422"), fx!("b444"), fx!("b411"), fx!("b440"), fx!("gray"),
        fx!("prog"), fx!("prog444"), fx!("rst"), fx!("rstp"), fx!("ff"), fx!("cmyk"),
        fx!("cmyk0"), fx!("exif"),
    ];

    fn rgb_of(a: &Image) -> Vec<u8> {
        a.px.iter().flat_map(|&p| [(p >> 16) as u8, (p >> 8) as u8, p as u8]).collect()
    }

    fn psnr(a: &Image, rgb: &[u8]) -> f64 {
        let x = rgb_of(a);
        assert_eq!(x.len(), rgb.len());
        let se: f64 = x.iter().zip(rgb).map(|(&a, &b)| (a as f64 - b as f64).powi(2)).sum();
        let mse = se / rgb.len() as f64;
        if mse == 0.0 { 99.0 } else { 10.0 * (255.0 * 255.0 / mse).log10() }
    }

    #[test]
    fn decode_fixtures() {
        for (n, j, r) in FIX {
            let img = decode(j).unwrap_or_else(|e| panic!("{n}: {e:?}"));
            let db = psnr(&img, r);
            std::println!("{n}: {}x{} {db:.1} dB", img.w, img.h);
            // PIL non interpola il 4:1:1 (replica i campioni), noi sì
            assert!(db > if n == "b411" { 30.0 } else { 40.0 }, "{n}: {db:.1} dB");
            assert!(img.px.iter().all(|p| p >> 24 == 0xFF));
        }
        assert_eq!(decode(FIX[7].1).map(|i| (i.w, i.h)), Ok((101, 77)));
    }

    #[test]
    fn roundtrip() {
        // rosa 70x46 molto contrastata: PIL alle stesse impostazioni dà 30.7/50.5/27.5/54.3 dB
        let src = decode(FIX[2].1).unwrap();
        let orig = rgb_of(&src);
        for (q, sub, opt, min) in [(90, true, false, 30.0), (90, false, false, 50.0), (75, true, true, 27.0), (100, false, true, 54.0)] {
            let e = encode_with(&src, q, sub, opt).unwrap();
            let db = psnr(&decode(&e).unwrap(), &orig);
            std::println!("q{q} sub{sub} opt{opt}: {} byte, {db:.1} dB", e.len());
            assert!(db > min, "q{q} {db:.1}");
        }
        // immagine fotografica liscia (sfumature e un disco morbido): sempre sopra i 30 dB
        let mut soft = Image::new(96, 64);
        for (i, p) in soft.px.iter_mut().enumerate() {
            let (x, y) = ((i % 96) as i32, (i / 96) as i32);
            let d = ((x - 40).pow(2) + (y - 30).pow(2)).min(900) * 255 / 900;
            *p = 0xFF00_0000 | ((x * 2 + 40) as u32) << 16 | ((y * 3 + 20) as u32) << 8 | d as u32;
        }
        for (q, sub) in [(50, true), (75, true), (90, false), (75, false)] {
            let db = psnr(&decode(&encode_with(&soft, q, sub, false).unwrap()).unwrap(), &rgb_of(&soft));
            std::println!("soft q{q} sub{sub}: {db:.1} dB");
            assert!(db > 35.0, "soft q{q} {db:.1}");
        }
        // l'Huffman ottimizzato pesa meno e decodifica identico
        for q in [10, 50, 90] {
            let (a, b) = (encode_with(&src, q, true, false).unwrap(), encode_with(&src, q, true, true).unwrap());
            assert!(b.len() < a.len(), "q{q}: {} >= {}", b.len(), a.len());
            assert_eq!(decode(&a), decode(&b));
        }
    }

    #[test]
    fn quality_monotonic() {
        let src = decode(FIX[2].1).unwrap();
        let orig = rgb_of(&src);
        let mut prev = (0usize, 0.0);
        for q in [1, 10, 30, 50, 70, 85, 100] {
            let e = encode(&src, q).unwrap();
            let db = psnr(&decode(&e).unwrap(), &orig);
            assert!(e.len() > prev.0 && db > prev.1, "q{q}: {} byte {db:.1} dB", e.len());
            prev = (e.len(), db);
        }
    }

    #[test]
    fn gray_and_odd_sizes() {
        // R=G=B: un solo componente; il grigio piatto torna identico
        let mut g = Image::new(3, 2);
        g.px.iter_mut().for_each(|p| *p = 0xFF80_8080);
        let e = encode(&g, 90).unwrap();
        assert_eq!(e[e.windows(2).position(|w| w == [0xFF, 0xC0]).unwrap() + 9], 1);
        assert_eq!(decode(&e).unwrap(), g);
        for (w, h) in [(1, 1), (17, 9), (33, 31)] {
            let mut img = Image::new(w, h);
            for (i, p) in img.px.iter_mut().enumerate() {
                *p = 0xFF00_0000 | if (i as u32 % w) < w / 2 { 0xC03020 } else { 0x2050D0 };
            }
            for sub in [false, true] {
                let d = decode(&encode_with(&img, 95, sub, true).unwrap()).unwrap();
                assert_eq!((d.w, d.h), (w, h));
                assert!(psnr(&d, &rgb_of(&img)) > if sub { 20.0 } else { 40.0 });
            }
        }
        assert_eq!(encode(&Image { w: 2, h: 2, px: vec![0; 3] }, 50), Err(Error::Format));
        assert_eq!(encode(&Image::default(), 50), Err(Error::Format));
    }

    #[test]
    fn exif_fields() {
        let e = exif(FIX[13].1).unwrap();
        assert_eq!((e.make.as_str(), e.model.as_str()), ("Canon", "EOS 5D"));
        assert_eq!(e.date, "2024:05:06 07:08:09");
        assert_eq!(e.orientation, 6);
        assert_eq!(e.exposure, Some((1, 250)));
        assert_eq!(e.fnumber.map(|(n, d)| n * 10 / d), Some(28));
        assert_eq!(e.iso, Some(400));
        assert_eq!(e.focal, Some((50, 1)));
        let (lat, lon) = e.gps.unwrap();
        assert!((lat - 45.5).abs() < 1e-9 && (lon + 9.26).abs() < 1e-9, "{lat} {lon}");
        assert!((e.altitude.unwrap() - 120.0).abs() < 1e-9);
        assert_eq!(orientation(FIX[13].1), 6);
        assert_eq!(orientation(FIX[0].1), 1);
        assert_eq!(exif(FIX[0].1), None);
        assert_eq!(orientation(b"nope"), 1);
    }

    #[test]
    fn bad_input() {
        assert_eq!(decode(b""), Err(Error::Format));
        assert_eq!(decode(b"\x89PNG\r\n"), Err(Error::Format));
        assert_eq!(decode(&[0xFF, 0xD8, 0xFF, 0xD9]), Err(Error::Format));
        // SOF3 (lossless) non gestito
        let mut l = FIX[0].1.to_vec();
        let i = l.windows(2).position(|w| w == [0xFF, 0xC0]).unwrap();
        l[i + 1] = 0xC3;
        assert_eq!(decode(&l), Err(Error::Unsupported));
        // scansione troncata: si decodifica quel che c'è; senza scansioni è Eof
        let j = FIX[0].1;
        assert_eq!(decode(&j[..j.len() - 200]).map(|i| (i.w, i.h)), Ok((70, 46)));
        let sos = j.windows(2).position(|w| w == [0xFF, 0xDA]).unwrap();
        assert_eq!(decode(&j[..sos]), Err(Error::Eof));
        assert_eq!(decode(&j[..sos - 3]), Err(Error::Eof));
        let p = FIX[6].1; // progressivo troncato a metà: le prime scansioni bastano
        assert!(psnr(&decode(&p[..p.len() / 2]).unwrap(), FIX[6].2) > 15.0);
        // dati rovinati in un intervallo di restart: si riparte dal marker successivo
        let mut r = FIX[8].1.to_vec();
        let i = r.windows(2).position(|w| w == [0xFF, 0xD1]).unwrap();
        r[i - 12..i - 2].fill(0x5A);
        let db = psnr(&decode(&r).unwrap(), FIX[8].2);
        assert!((18.0..40.0).contains(&db), "{db:.1}");
        // file troncati e byte alterati: mai panic
        let mut seed = 0x1234_5678u32;
        for (_, j, _) in FIX {
            for cut in (0..j.len()).step_by(61) {
                let _ = decode(&j[..cut]);
            }
            for _ in 0..200 {
                let mut m = j.to_vec();
                for _ in 0..4 {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    let k = (seed >> 8) as usize % m.len();
                    m[k] = (seed >> 24) as u8;
                }
                let _ = decode(&m);
                let _ = exif(&m);
            }
        }
    }
}
