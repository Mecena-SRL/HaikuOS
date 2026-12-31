//! LZMA e LZMA2 (formati pubblici di 7-Zip).
use alloc::vec::Vec;

pub struct Range<'a> {
    b: &'a [u8],
    at: usize,
    r: u32,
    c: u32,
}
impl<'a> Range<'a> {
    pub fn new(b: &'a [u8]) -> Option<Self> {
        Some(Range { b, at: 5, r: !0, c: u32::from_be_bytes(b.get(1..5)?.try_into().ok()?) })
    }
    fn norma(&mut self) -> Option<()> {
        if self.r < 1 << 24 {
            self.r <<= 8;
            self.c = self.c << 8 | *self.b.get(self.at)? as u32;
            self.at += 1;
        }
        Some(())
    }
    pub fn bit(&mut self, p: &mut u16) -> Option<usize> {
        self.norma()?;
        let x = (self.r >> 11) * *p as u32;
        Some(if self.c < x {
            self.r = x;
            *p += (2048 - *p) >> 5;
            0
        } else {
            self.r -= x;
            self.c -= x;
            *p -= *p >> 5;
            1
        })
    }
    /// `n` bit alla pari.
    fn pari(&mut self, n: u32) -> Option<usize> {
        let mut v = 0;
        for _ in 0..n {
            self.norma()?;
            self.r >>= 1;
            let b = self.c >= self.r;
            if b { self.c -= self.r; }
            v = v << 1 | b as usize;
        }
        Some(v)
    }
    fn albero(&mut self, p: &mut [u16], n: u32) -> Option<usize> {
        let mut m = 1;
        for _ in 0..n {
            m = m << 1 | self.bit(p.get_mut(m)?)?;
        }
        Some(m - (1 << n))
    }
    fn rovescio(&mut self, p: &mut [u16], n: u32) -> Option<usize> {
        let (mut m, mut v) = (1, 0);
        for i in 0..n {
            let b = self.bit(p.get_mut(m)?)?;
            m = m << 1 | b;
            v |= b << i;
        }
        Some(v)
    }
}
pub const P: u16 = 1024;
struct Lung([u16; 2], [[u16; 8]; 16], [[u16; 8]; 16], [u16; 256]);
impl Lung {
    fn new() -> Self {
        Lung([P; 2], [[P; 8]; 16], [[P; 8]; 16], [P; 256])
    }
    fn leggi(&mut self, r: &mut Range, ps: usize) -> Option<usize> {
        Some(2 + if r.bit(&mut self.0[0])? == 0 { r.albero(&mut self.1[ps], 3)? } else if r.bit(&mut self.0[1])? == 0 { 8 + r.albero(&mut self.2[ps], 3)? } else { 16 + r.albero(&mut self.3, 8)? })
    }
}

/// Quello che si è imparato fin qui.
struct Stato {
    lc: usize,
    lp: usize,
    pb: usize,
    lett: Vec<u16>,
    copia: [[u16; 16]; 12],
    rep: [u16; 12],
    rep0: [u16; 12],
    corto: [[u16; 16]; 12],
    rep1: [u16; 12],
    rep2: [u16; 12],
    slot: [[u16; 64]; 4],
    spec: [u16; 128],
    fine: [u16; 16],
    l0: Lung,
    l1: Lung,
    st: usize,
    lontani: [usize; 4],
}
impl Stato {
    /// `d`: tre numeri in un byte, su come si contano i bit.
    fn new(d: u8) -> Option<Self> {
        let d = Some(d as usize).filter(|&d| d < 225)?;
        let (lc, lp, pb) = (d % 9, d / 9 % 5, d / 45);
        Some(Stato {
            lc, lp, pb,
            lett: alloc::vec![P; 0x300 << (lc + lp)],
            copia: [[P; 16]; 12], rep: [P; 12], rep0: [P; 12], corto: [[P; 16]; 12], rep1: [P; 12], rep2: [P; 12],
            slot: [[P; 64]; 4], spec: [P; 128], fine: [P; 16],
            l0: Lung::new(), l1: Lung::new(), st: 0, lontani: [0; 4],
        })
    }
    /// Una lettera o una copia, in coda a `o` che comincia da `da`. Falso: è finito.
    fn passo(&mut self, r: &mut Range, o: &mut Vec<u8>, da: usize) -> Option<bool> {
        let (qui, st) = (o.len() - da, self.st);
        let ps = qui & ((1 << self.pb) - 1);
        let indietro = |o: &Vec<u8>, n: usize| (n < qui).then(|| o.len() - 1 - n);
        if r.bit(&mut self.copia[st][ps])? == 0 {
            let prima = if qui == 0 { 0 } else { o[o.len() - 1] as usize };
            let i = ((qui & ((1 << self.lp) - 1)) << self.lc) + (prima >> (8 - self.lc));
            let p = &mut self.lett[0x300 * i..0x300 * (i + 1)];
            let mut m = 1;
            if st >= 7 {
                let mut v = o[indietro(o, self.lontani[0])?] as usize;
                while m < 0x100 {
                    let b = v >> 7 & 1;
                    v <<= 1;
                    let x = r.bit(&mut p[((1 + b) << 8) + m])?;
                    m = m << 1 | x;
                    if x != b { break; }
                }
            }
            while m < 0x100 {
                m = m << 1 | r.bit(&mut p[m])?;
            }
            o.push(m as u8);
            self.st = if st < 4 { 0 } else if st < 10 { st - 3 } else { st - 6 };
            return Some(true);
        }
        let n = if r.bit(&mut self.rep[st])? == 1 {
            if r.bit(&mut self.rep0[st])? == 0 {
                if r.bit(&mut self.corto[st][ps])? == 0 {
                    self.st = if st < 7 { 9 } else { 11 };
                    o.push(o[indietro(o, self.lontani[0])?]);
                    return Some(true);
                }
            } else {
                let i = if r.bit(&mut self.rep1[st])? == 0 { 1 } else { 2 + r.bit(&mut self.rep2[st])? };
                self.lontani[..=i].rotate_right(1);
            }
            self.st = if st < 7 { 8 } else { 11 };
            self.l1.leggi(r, ps)?
        } else {
            let n = self.l0.leggi(r, ps)?;
            self.st = if st < 7 { 7 } else { 10 };
            let s = r.albero(&mut self.slot[(n - 2).min(3)], 6)?;
            let e = (s as u32 / 2).saturating_sub(1);
            let base = if s < 4 { s } else { (2 | s & 1) << e };
            let d = base + if s < 4 { 0 } else if s < 14 { r.rovescio(&mut self.spec[base - s..], e)? } else { (r.pari(e - 4)? << 4) + r.rovescio(&mut self.fine, 4)? };
            // Il segno che è finito.
            if d == 0xFFFF_FFFF { return Some(false); }
            self.lontani.rotate_right(1);
            self.lontani[0] = d;
            n
        };
        let i = indietro(o, self.lontani[0])?;
        for i in i..i + n {
            o.push(o[i]);
        }
        Some(true)
    }
}

/// LZMA: cinque byte di proprietà, poi i dati fino alla loro fine. Se finiscono prima del segno, quello che c'era.
pub fn apri(b: &[u8], max: usize) -> Option<Vec<u8>> {
    let (mut s, mut r, mut o) = (Stato::new(*b.first()?)?, Range::new(b.get(5..)?)?, Vec::new());
    while o.len() <= max {
        match s.passo(&mut r, &mut o, 0) {
            Some(true) => {}
            Some(false) => return Some(o),
            None => return Some(o).filter(|o| !o.is_empty()),
        }
    }
    None
}

/// LZMA di cui si sa quanto è lungo, con le proprietà a parte. `posto`: quanto ne servirà a chi lo riceve.
pub fn esatti(p: u8, b: &[u8], n: usize, posto: usize) -> Option<Vec<u8>> {
    let mut o = Vec::new();
    o.try_reserve_exact(n.max(posto)).ok()?;
    esatti_in(p, b, n, &mut o).then_some(o)
}

/// Quanto può andare oltre la fine una copia sbagliata.
pub const AVANZO: usize = 273;

/// Come `esatti`, in un posto già pronto e vuoto: con `n + AVANZO` byte di spazio non chiede altra memoria per i dati.
pub fn esatti_in(p: u8, b: &[u8], n: usize, o: &mut Vec<u8>) -> bool {
    let (Some(mut s), Some(mut r)) = (Stato::new(p), Range::new(b)) else { return false };
    while o.len() < n {
        if s.passo(&mut r, o, 0) != Some(true) { break; }
    }
    o.len() == n
}

/// LZMA2: pezzi con la loro misura, fino a uno zero. Il byte di proprietà che lo precede non serve.
pub fn apri2(b: &[u8], max: usize) -> Option<Vec<u8>> {
    let (mut o, mut at, mut da, mut s) = (Vec::new(), 0, 0, None);
    let due = |at: usize| b.get(at..at + 2).map(|x| (x[0] as usize) << 8 | x[1] as usize);
    loop {
        let c = *b.get(at)?;
        if c == 0 { return Some(o); }
        // Da qui non si guarda più indietro.
        if c == 1 || c >= 0xE0 { da = o.len(); }
        let n = due(at + 1)? + 1 + if c >= 0x80 { (c as usize & 31) << 16 } else { 0 };
        if o.len() + n > max { return None; }
        if c < 0x80 {
            o.extend(b.get(at + 3..at + 3 + n)?);
            at += 3 + n;
            continue;
        }
        let k = due(at + 3)? + 1;
        at += 5;
        if c >= 0xC0 {
            s = Some(Stato::new(*b.get(at)?)?);
            at += 1;
        } else if c >= 0xA0 {
            let v: &Stato = s.as_ref()?;
            s = Some(Stato::new((v.lc + 9 * (v.lp + 5 * v.pb)) as u8)?);
        }
        let (s, mut r, fine) = (s.as_mut()?, Range::new(b.get(at..at + k)?)?, o.len() + n);
        while o.len() < fine {
            if !s.passo(&mut r, &mut o, da)? { return None; }
        }
        if o.len() != fine { return None; }
        at += k;
    }
}
