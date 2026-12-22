//! LZMA (formato pubblico di 7-Zip): cinque byte di proprietà, poi i dati fino alla loro fine.
use alloc::vec::Vec;

struct Range<'a> {
    b: &'a [u8],
    at: usize,
    r: u32,
    c: u32,
}
impl Range<'_> {
    fn norma(&mut self) -> Option<()> {
        if self.r < 1 << 24 {
            self.r <<= 8;
            self.c = self.c << 8 | *self.b.get(self.at)? as u32;
            self.at += 1;
        }
        Some(())
    }
    fn bit(&mut self, p: &mut u16) -> Option<usize> {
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
const P: u16 = 1024;
struct Lung([u16; 2], [[u16; 8]; 16], [[u16; 8]; 16], [u16; 256]);
impl Lung {
    fn new() -> Self {
        Lung([P; 2], [[P; 8]; 16], [[P; 8]; 16], [P; 256])
    }
    fn leggi(&mut self, r: &mut Range, ps: usize) -> Option<usize> {
        Some(2 + if r.bit(&mut self.0[0])? == 0 { r.albero(&mut self.1[ps], 3)? } else if r.bit(&mut self.0[1])? == 0 { 8 + r.albero(&mut self.2[ps], 3)? } else { 16 + r.albero(&mut self.3, 8)? })
    }
}

/// Aggiunge a `o` quello che c'è in `b`, al più `max` byte. `None`: rovinato; se i dati finiscono prima, quello che c'era.
pub fn apri(b: &[u8], max: usize) -> Option<Vec<u8>> {
    let d = *b.first().filter(|&&d| d < 225)? as usize;
    let (lc, lp, pb) = (d % 9, d / 9 % 5, d / 45);
    let mut r = Range { b, at: 10, r: !0, c: u32::from_be_bytes(b.get(6..10)?.try_into().ok()?) };
    let mut o = Vec::new();
    let mut lett = alloc::vec![P; 0x300 << (lc + lp)];
    let (mut e_match, mut e_rep, mut e_rep0, mut e_corto, mut e_rep1, mut e_rep2) = ([[P; 16]; 12], [P; 12], [P; 12], [[P; 16]; 12], [P; 12], [P; 12]);
    let (mut slot, mut spec, mut fine) = ([[P; 64]; 4], [P; 128], [P; 16]);
    let (mut l0, mut l1) = (Lung::new(), Lung::new());
    let (mut st, mut rep) = (0usize, [0usize; 4]);
    let mut giro = |o: &mut Vec<u8>| -> Option<bool> {
        let ps = o.len() & ((1 << pb) - 1);
        if r.bit(&mut e_match[st][ps])? == 0 {
            let prima = o.last().copied().unwrap_or(0) as usize;
            let i = ((o.len() & ((1 << lp) - 1)) << lc) + (prima >> (8 - lc));
            let p = &mut lett[0x300 * i..0x300 * (i + 1)];
            let mut m = 1;
            if st >= 7 {
                let mut v = *o.get(o.len().checked_sub(rep[0] + 1)?)? as usize;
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
            st = if st < 4 { 0 } else if st < 10 { st - 3 } else { st - 6 };
            return Some(true);
        }
        let n = if r.bit(&mut e_rep[st])? == 1 {
            if o.is_empty() { return None; }
            if r.bit(&mut e_rep0[st])? == 0 {
                if r.bit(&mut e_corto[st][ps])? == 0 {
                    st = if st < 7 { 9 } else { 11 };
                    o.push(*o.get(o.len().checked_sub(rep[0] + 1)?)?);
                    return Some(true);
                }
            } else {
                let i = if r.bit(&mut e_rep1[st])? == 0 { 1 } else { 2 + r.bit(&mut e_rep2[st])? };
                rep[..=i].rotate_right(1);
            }
            st = if st < 7 { 8 } else { 11 };
            l1.leggi(&mut r, ps)?
        } else {
            let n = l0.leggi(&mut r, ps)?;
            st = if st < 7 { 7 } else { 10 };
            let s = r.albero(&mut slot[(n - 2).min(3)], 6)?;
            let e = (s as u32 / 2).saturating_sub(1);
            let base = if s < 4 { s } else { (2 | s & 1) << e };
            let d = base + if s < 4 { 0 } else if s < 14 { r.rovescio(&mut spec[base - s..], e)? } else { (r.pari(e - 4)? << 4) + r.rovescio(&mut fine, 4)? };
            // Il segno che è finito.
            if d == 0xFFFF_FFFF { return Some(false); }
            rep = [d, rep[0], rep[1], rep[2]];
            n
        };
        let da = o.len().checked_sub(rep[0] + 1)?;
        for i in da..da + n {
            o.push(o[i]);
        }
        Some(true)
    };
    while o.len() <= max {
        match giro(&mut o) {
            Some(true) => {}
            Some(false) => return Some(o),
            None => return Some(o).filter(|o| !o.is_empty()),
        }
    }
    None
}
